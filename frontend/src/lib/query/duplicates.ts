"use client";

import { useInfiniteQuery, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import { bffFetch } from "@/lib/api/client";
import { groupFiltersParams, type GroupFilters } from "@/lib/domain/group-filters";
import { queryKeys } from "./keys";

export interface DuplicateGroup {
  entity_id: string;
  member_count: number;
  members: string[];
  /** The group's confidence: the average of every member's attachment to the
   * group, master included, computed once server-side and displayed verbatim.
   * Null when the group carries no scored or asserted evidence. */
  group_confidence?: number | null;
  /** The strongest-attached member — the data-derived master. */
  master_record_key?: string | null;
  /** Per-member attachment confidence, keyed by record key. */
  member_confidences?: Record<string, number>;
  /** Distinct model versions that scored the group's edges. */
  model_versions?: string[];
  /** Distinct comparison columns the group's scored evidence names. */
  matched_fields?: string[];
  /** The group carries an active steward always-assertion among its members. */
  verified?: boolean;
  // Person preview fields (present for person-entity orgs).
  given_name?: string | null;
  family_name?: string | null;
  email?: string | null;
  // Account preview fields (present for account-entity orgs).
  company_name?: string | null;
  domain?: string | null;
}

export interface DuplicatesPage {
  items: DuplicateGroup[];
  snapshot: number;
  next_cursor: string | null;
}

export function useDuplicates(org: string, ds: string, filters: GroupFilters) {
  return useInfiniteQuery({
    // The filters are part of the key: two filter states are two lists.
    queryKey: [...queryKeys.org(org), "duplicates", groupFiltersParams(filters)],
    queryFn: ({ pageParam }) => {
      const params = new URLSearchParams({ limit: "50", ...groupFiltersParams(filters) });
      if (pageParam) params.set("cursor", pageParam);
      return bffFetch(`/api/orgs/${org}/datasets/${ds}/duplicates?${params.toString()}`);
    },
    initialPageParam: "",
    getNextPageParam: (last) => last.next_cursor ?? undefined,
  });
}

export interface MatchScoreRow {
  rec_a_key: string;
  rec_b_key: string;
  match_probability: number;
  /** The server's 1–100 display projection of `match_probability`. */
  confidence?: number;
  model_version: string;
  evidence: Record<string, unknown> | null;
  scored_at: string | null;
}

/**
 * Scored pairs inside a probability band — the audit read over auto-merge's
 * own evidence (design §5.3: "show me everything merged between .95 and .97").
 */
export function useMatchScores(org: string, ds: string, band: { low: number; high: number }) {
  return useQuery({
    queryKey: [...queryKeys.org(org), "match-scores", band.low, band.high],
    queryFn: () => {
      const params = new URLSearchParams({
        limit: "200",
        band_low: String(band.low),
        band_high: String(band.high),
      });
      return bffFetch(`/api/orgs/${org}/datasets/${ds}/match-scores?${params.toString()}`);
    },
    staleTime: 30_000,
  });
}

export interface MatchPreviewPair {
  rec_a_key: string;
  rec_b_key: string;
  match_probability: number;
  /** The server's 1–100 display projection of `match_probability`. */
  confidence?: number;
  evidence: Record<string, unknown> | null;
}

export interface MatchPreviewResult {
  total: number;
  would_auto_merge: number;
  would_review: number;
  sample: MatchPreviewPair[];
}

/**
 * Score-only match preview (frontend-design §7.16): run the committed model over
 * the current corpus and see what it WOULD match, bucketed by the config
 * thresholds. Read-only on the backend (writes nothing). Gated behind `enabled`
 * so the (heavy) scoring runs only when the steward asks for it.
 */
export function useMatchPreview(org: string, ds: string, enabled: boolean) {
  return useQuery({
    queryKey: [...queryKeys.org(org), "match-preview"],
    queryFn: () => bffFetch(`/api/orgs/${org}/datasets/${ds}/match-preview?limit=50`),
    enabled,
    staleTime: 30_000,
  });
}

/**
 * er-server's answer to a written rule (`add_assertion`). The rule is always a
 * STAGED action: with `apply_now` it is handed to an `apply_corrections` job,
 * named here, which applies it; without, it waits for the next run. This type
 * used to say `applied | staged` with an `assertion_id`, which is what the
 * mock answered and the server never has, so a branch on `applied` was dead
 * in production and its copy ("queued behind the current run") was what every
 * real steward saw.
 */
export interface AssertionWrite {
  status: "staged";
  action_id: string;
  apply_job?: string;
}

/** Write one durable always/never assertion for an ad-hoc pair. */
export function useAddAssertion(org: string, ds: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: { kind: "always" | "never"; a: string; b: string; note?: string }) =>
      bffFetch(`/api/orgs/${org}/datasets/${ds}/assertions`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ ...body, apply_now: true }),
      }),
    onSettled: () => {
      void queryClient.invalidateQueries({ queryKey: [...queryKeys.org(org), "assertions"] });
      void queryClient.invalidateQueries({ queryKey: [...queryKeys.org(org), "duplicates"] });
      void queryClient.invalidateQueries({ queryKey: [...queryKeys.org(org), "staged"] });
      void queryClient.invalidateQueries({ queryKey: queryKeys.metrics(org, ds) });
      void queryClient.invalidateQueries({ queryKey: queryKeys.jobs(org, ds) });
    },
  });
}

declare module "@/lib/api/contract" {
  interface BffResponseOverrides {
    r_18dad37bd2ddcf89: [`/api/orgs/${string}/datasets/${string}/duplicates`, DuplicatesPage];
    r_9c862c2128783ac4: [
      `/api/orgs/${string}/datasets/${string}/match-scores`,
      { items: MatchScoreRow[]; snapshot: number },
    ];
    r_35fa47459542d933: [
      `/api/orgs/${string}/datasets/${string}/match-preview`,
      MatchPreviewResult,
    ];
    r_80017599629da91b: [`post /api/orgs/${string}/datasets/${string}/assertions`, AssertionWrite];
  }
}
