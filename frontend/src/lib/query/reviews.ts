"use client";

import { useEffect, useState } from "react";
import {
  useInfiniteQuery,
  useMutation,
  useQueries,
  useQuery,
  useQueryClient,
  type InfiniteData,
  type QueryClient,
} from "@tanstack/react-query";

import { bffFetch } from "@/lib/api/client";
import type { EntityType } from "@/lib/domain/attributes";
import { chunkRecordKeys, namesByKey } from "@/lib/domain/record-names";
import type { GoldenRecord } from "./hooks";
import { queryKeys } from "./keys";

export type Resolution = "match" | "no_match" | "dismiss";

export interface ReviewRow {
  id: string;
  subject_type: string;
  rec_a_key: string | null;
  rec_b_key: string | null;
  entity_id: string | null;
  reason: string;
  match_probability: number | null;
  /** The score as the product shows it: the server's own 1–100 projection,
   * floored to its display integer. Render it verbatim — never re-project
   * `match_probability` client-side. Absent on structural escalations, which
   * carry no score. */
  confidence?: number | null;
  waterfall: Record<string, unknown> | null;
  status: string;
  first_seen_run_id: string;
  last_seen_run_id: string;
}

export interface ReviewPage {
  items: ReviewRow[];
  next_cursor: string | null;
  /**
   * How many OPEN reviews a confidence band excluded for having no score.
   *
   * A `never_unsatisfiable` escalation is a structural contradiction rather
   * than a scored pair, so it is in no band — and it is the highest-priority
   * item in the queue. The server reports the count so the inbox can SAY what
   * the band is hiding; vanishing behind a slider is how it goes unanswered.
   * Absent (0) when no band is active.
   */
  unscored_hidden?: number;
}

/**
 * er-server's answer to a single review decision (`resolve_review`): always a
 * STAGED steward action, never applied by this request, and with no job. It
 * waits in the staged queue until an `apply_corrections` job drains it, and
 * only an `apply_now` write (or the inbox's "Apply them now") starts one. The
 * type used to say `applied | staged`, copied from a mock that answered
 * `applied` two times in three.
 */
export interface ResolveResult {
  status: "staged";
  action_id: string;
}

/** A confidence band on the inbox: `null` on either side means unbounded. */
export interface ReviewBand {
  min: number | null;
  max: number | null;
}

const inboxKey = (org: string, reason: string | null, band: ReviewBand) =>
  [
    ...queryKeys.org(org),
    "review-inbox",
    reason ?? "all",
    band.min ?? "any",
    band.max ?? "any",
  ] as const;

export function useReviewInbox(
  org: string,
  ds: string,
  reason: string | null,
  band: ReviewBand = { min: null, max: null },
) {
  return useInfiniteQuery({
    queryKey: inboxKey(org, reason, band),
    queryFn: ({ pageParam }) => {
      // `status=open` is sent EXPLICITLY. It was never sent, the mock defaulted
      // to open, and the server ignored the parameter entirely — so the real
      // inbox listed resolved reviews on every refetch while the mock-backed
      // test stayed green. Both halves are fixed; this is the half that asks.
      const params = new URLSearchParams({ limit: "50", status: "open" });
      if (reason) params.set("reason", reason);
      if (band.min !== null) params.set("min_probability", String(band.min));
      if (band.max !== null) params.set("max_probability", String(band.max));
      if (pageParam) params.set("cursor", pageParam);
      return bffFetch(`/api/orgs/${org}/datasets/${ds}/reviews?${params.toString()}`);
    },
    initialPageParam: "",
    getNextPageParam: (last) => last.next_cursor ?? undefined,
  });
}

/** Remove reviews from every cached inbox page for the org — the optimistic
 * half a verdict and the merge dialog's submit share. */
export function dropReviewsFromInboxCache(
  queryClient: QueryClient,
  org: string,
  ids: ReadonlySet<string>,
) {
  const pages = queryClient.getQueriesData<InfiniteData<ReviewPage>>({
    queryKey: [...queryKeys.org(org), "review-inbox"],
  });
  for (const [key, data] of pages) {
    queryClient.setQueryData(key, dropReviews(data, ids));
  }
}

function dropReviews(
  data: InfiniteData<ReviewPage> | undefined,
  ids: ReadonlySet<string>,
): InfiniteData<ReviewPage> | undefined {
  if (!data) return data;
  return {
    ...data,
    pages: data.pages.map((page) => ({
      ...page,
      items: page.items.filter((item) => !ids.has(item.id)),
    })),
  };
}

/** Resolve one review. Optimistic removal from the inbox; the honest lake-state
 * chip comes from the response `status` — never guessed. */
export function useResolveReview(org: string, ds: string, onSuccess: () => void) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ reviewId, resolution }: { reviewId: string; resolution: Resolution }) =>
      bffFetch(`/api/orgs/${org}/datasets/${ds}/reviews/${reviewId}/resolve`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ resolution }),
      }),
    // A steward can submit the next row before this one finishes. Hook-level
    // callbacks run for every mutation, including after the observer moves on.
    onSuccess,
    onMutate: async ({ reviewId }) => {
      await queryClient.cancelQueries({ queryKey: [...queryKeys.org(org), "review-inbox"] });
      const snapshots = queryClient.getQueriesData<InfiniteData<ReviewPage>>({
        queryKey: [...queryKeys.org(org), "review-inbox"],
      });
      for (const [key, data] of snapshots) {
        queryClient.setQueryData(key, dropReviews(data, new Set([reviewId])));
      }
      return { snapshots };
    },
    onError: (_error, _vars, context) => {
      for (const [key, data] of context?.snapshots ?? []) {
        queryClient.setQueryData(key, data);
      }
    },
    onSettled: () => {
      void queryClient.invalidateQueries({ queryKey: [...queryKeys.org(org), "staged"] });
      void queryClient.invalidateQueries({ queryKey: queryKeys.metrics(org, ds) });
    },
  });
}

/**
 * A bulk decision as the server answers it (`StagedBatch` /
 * `StagedBatchApplied`): one staged action per item, and the apply job when
 * `apply_now` enqueued one. It reports no per-item outcome and no failure
 * count; this type used to declare both, because the mock invented them
 * (#1354), so a multi-chunk batch summed two `undefined`s into `NaN`.
 */
export interface BulkResult {
  status: "staged";
  action_ids: string[];
  apply_job?: string;
}

/** The server's per-call ceiling on bulk resolve (one writer-lock window). */
export const BULK_RESOLVE_CHUNK = 200;

/** The honest ceiling on "select everything matching this filter". */
export const SELECT_ALL_CAP = 2_000;

/**
 * Walk the inbox cursor pages and collect ids for the whole filter, up to
 * {@link SELECT_ALL_CAP}. Returns the ids and whether the cap truncated them —
 * a capped selection must say so rather than read as "everything".
 */
export async function fetchReviewIdsMatching(
  org: string,
  ds: string,
  reason: string | null,
  onProgress?: (count: number) => void,
): Promise<{ ids: string[]; capped: boolean }> {
  const ids: string[] = [];
  let cursor: string | null = null;
  for (;;) {
    const params = new URLSearchParams({ limit: "200" });
    if (reason) params.set("reason", reason);
    if (cursor) params.set("cursor", cursor);
    const page: ReviewPage = await bffFetch(
      `/api/orgs/${org}/datasets/${ds}/reviews?${params.toString()}`,
    );
    for (const item of page.items) {
      if (ids.length >= SELECT_ALL_CAP) return { ids, capped: true };
      ids.push(item.id);
    }
    onProgress?.(ids.length);
    cursor = page.next_cursor;
    if (cursor === null) return { ids, capped: false };
  }
}

export function useBulkResolve(org: string, ds: string) {
  const queryClient = useQueryClient();
  return useMutation({
    // Chunked to the server's 200-per-lock-window cap: a select-all batch posts
    // sequential chunks, and the honest applied|staged chip reports the last.
    mutationFn: async (body: { items: { review_id: string; resolution: Resolution }[] }) => {
      let combined: BulkResult | null = null;
      for (let start = 0; start < body.items.length; start += BULK_RESOLVE_CHUNK) {
        const chunk = body.items.slice(start, start + BULK_RESOLVE_CHUNK);
        const result = await bffFetch(`/api/orgs/${org}/datasets/${ds}/reviews/bulk-resolve`, {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({ items: chunk, apply_now: true }),
        });
        combined = combined
          ? { ...result, action_ids: [...combined.action_ids, ...result.action_ids] }
          : result;
      }
      if (combined === null) throw new Error("bulk resolve needs at least one item");
      return combined;
    },
    onSuccess: (_result, variables) => {
      const ids = new Set(variables.items.map((item) => item.review_id));
      const snapshots = queryClient.getQueriesData<InfiniteData<ReviewPage>>({
        queryKey: [...queryKeys.org(org), "review-inbox"],
      });
      for (const [key, data] of snapshots) {
        queryClient.setQueryData(key, dropReviews(data, ids));
      }
    },
    onSettled: () => {
      void queryClient.invalidateQueries({ queryKey: [...queryKeys.org(org), "staged"] });
      void queryClient.invalidateQueries({ queryKey: queryKeys.metrics(org, ds) });
      void queryClient.invalidateQueries({ queryKey: queryKeys.jobs(org, ds) });
    },
  });
}

export interface SourceRecord {
  record_key: string;
  source_system: string;
  source_record_id: string;
  attributes: Record<string, unknown>;
  /** Row-level steward verification (2.9). */
  verified?: boolean;
  /** The attributes carrying an active cell-level verification. */
  verified_attributes?: string[];
}

/**
 * The two source records behind a review pair — the compare grid's read.
 *
 * Review rows carry keys and weight evidence only, so the field-by-field view
 * needs this lookup. Keyed by the pair so switching rows in the inbox reuses a
 * cached page instead of refetching what the steward just saw.
 */
/** The two source records a review compares: one read, shared by the grid and the prefetch. */
function recordPairQuery(org: string, ds: string, keyA: string, keyB: string) {
  return {
    queryKey: [...queryKeys.org(org), "record-pair", keyA, keyB],
    queryFn: () => {
      const params = new URLSearchParams();
      params.append("key", keyA);
      params.append("key", keyB);
      return bffFetch(`/api/orgs/${org}/datasets/${ds}/records?${params.toString()}`);
    },
    staleTime: 60_000,
  };
}

/**
 * A name for each record key in the queue, so a row can say who it is about
 * before which rows it is.
 *
 * Review rows carry keys only, so this is the one read the redesign added to
 * the inbox: the same records endpoint the compare grid uses, asked for a
 * whole page of keys at once. It is chunked because the server answers at
 * most 50 keys per request and drops the rest silently (`chunkRecordKeys`),
 * which makes a 50-row page two requests.
 *
 * Returns whatever has landed so far. A key with no entry is not an error and
 * not a loading state the row shows: the row keeps its keys and gains a name
 * when one arrives, with no skeleton and no motion, because the queue is
 * worked by keyboard (motion.md's frequency gate).
 */
export function useRecordNames(
  org: string,
  ds: string,
  keys: readonly (string | null)[],
  entityType: EntityType,
): Map<string, string> {
  const chunks = chunkRecordKeys(keys);
  const results = useQueries({
    queries: chunks.map((chunk) => ({
      queryKey: [...queryKeys.org(org), "record-names", ds, chunk.join("|")],
      queryFn: () => {
        const params = new URLSearchParams();
        for (const key of chunk) params.append("key", key);
        return bffFetch(`/api/orgs/${org}/datasets/${ds}/records?${params.toString()}`);
      },
      staleTime: 60_000,
    })),
  });
  return namesByKey(
    results.flatMap((result) => result.data?.items ?? []),
    entityType,
  );
}

export function useRecordPair(org: string, ds: string, keyA: string | null, keyB: string | null) {
  return useQuery({
    ...recordPairQuery(org, ds, keyA ?? "", keyB ?? ""),
    enabled: keyA !== null && keyB !== null,
  });
}

/**
 * Fetch the record pairs around the inbox's cursor before they are needed
 * (#1357), so j, k and a verdict land on loaded records rather than the
 * field grid's skeleton. "Fast above all" is the design doc's first line on
 * this screen, and a steward working a queue by keyboard presses a key every
 * second or so.
 *
 * One behind (k) and two ahead (j). Two because a verdict resolves the active
 * review out of the list, so the next one slides under the cursor, and the one
 * after it is what the next verdict lands on. The cache dedupes, so a pair is
 * fetched once however often the cursor passes it.
 */
export function usePrefetchRecordPairs(
  org: string,
  ds: string,
  reviews: readonly Pick<ReviewRow, "rec_a_key" | "rec_b_key">[],
  cursor: number,
) {
  const queryClient = useQueryClient();
  useEffect(() => {
    for (const offset of [1, -1, 2]) {
      const review = reviews[cursor + offset];
      if (!review?.rec_a_key || !review.rec_b_key) continue;
      // `query` reads the cache first and fetches only a stale pair. A failed
      // prefetch is not an error: the grid fetches again when it is shown.
      void queryClient
        .query(recordPairQuery(org, ds, review.rec_a_key, review.rec_b_key))
        .catch(() => undefined);
    }
  }, [queryClient, org, ds, reviews, cursor]);
}

export function useStagedCount(org: string, ds: string) {
  return useQuery({
    queryKey: [...queryKeys.org(org), "staged"],
    queryFn: () => bffFetch(`/api/orgs/${org}/datasets/${ds}/staged`),
    refetchInterval: 15_000,
    select: (data) => data.pending_count,
  });
}

export interface AssertionRow {
  assertion_id: string;
  rec_a_key: string;
  rec_b_key: string;
  kind: "always" | "never";
  active: boolean;
  created_by: string;
  created_at: string;
  retracted_by: string | null;
  retracted_at: string | null;
  note: string | null;
}

export function useAssertions(org: string, ds: string, includeRetracted: boolean) {
  return useInfiniteQuery({
    queryKey: [...queryKeys.org(org), "assertions", includeRetracted],
    queryFn: ({ pageParam }) => {
      const params = new URLSearchParams({ limit: "100" });
      if (includeRetracted) params.set("include_retracted", "true");
      if (pageParam) params.set("cursor", pageParam);
      return bffFetch(`/api/orgs/${org}/datasets/${ds}/assertions?${params.toString()}`);
    },
    initialPageParam: "",
    getNextPageParam: (last) => last.next_cursor ?? undefined,
  });
}

export function useRetractAssertion(org: string, ds: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (assertionId: string) =>
      bffFetch(`/api/orgs/${org}/datasets/${ds}/assertions/${assertionId}`, {
        method: "DELETE",
      }),
    onSettled: () => {
      void queryClient.invalidateQueries({ queryKey: [...queryKeys.org(org), "assertions"] });
      void queryClient.invalidateQueries({ queryKey: [...queryKeys.org(org), "contradictions"] });
    },
  });
}

export interface Contradiction {
  rec_a_key: string;
  rec_b_key: string;
  never_assertion_id: string;
  always_assertion_ids: string[];
  component: string[];
}

export function useContradictions(org: string, ds: string) {
  return useQuery({
    queryKey: [...queryKeys.org(org), "contradictions"],
    queryFn: () => bffFetch(`/api/orgs/${org}/datasets/${ds}/assertions/contradictions`),
    select: (data) => data.contradictions,
  });
}

export interface EntityMergePreview {
  version: string;
  source: GoldenRecord;
  target: GoldenRecord;
  source_members: string[];
  target_count: number;
  pair: [string, string];
}

function entityMergePath(
  org: string,
  ds: string,
  entityId: string,
): `/api/orgs/${string}/datasets/${string}/golden-records/${string}/merge` {
  return `/api/orgs/${org}/datasets/${ds}/golden-records/${encodeURIComponent(entityId)}/merge`;
}

export interface EntityMergeConfirmation {
  status: "staged";
  action_id: string;
  apply_job: string;
}

export function useEntityMergePreview(
  org: string,
  ds: string,
  sourceId: string,
  targetId: string | null,
  open: boolean,
) {
  return useQuery({
    queryKey: [...queryKeys.entity(org, ds, sourceId), "merge-preview", targetId],
    enabled: open && targetId !== null,
    retry: false,
    queryFn: ({ signal }) =>
      bffFetch(`${entityMergePath(org, ds, sourceId)}/preview`, {
        method: "POST",
        signal,
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ target_id: targetId }),
      }),
  });
}

export function useConfirmEntityMerge(org: string, ds: string, sourceId: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: { target_id: string; version: string }) =>
      bffFetch(`${entityMergePath(org, ds, sourceId)}/confirm`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(body),
      }),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: [...queryKeys.org(org), "assertions"] });
      void queryClient.invalidateQueries({ queryKey: [...queryKeys.org(org), "duplicates"] });
      void queryClient.invalidateQueries({ queryKey: [...queryKeys.org(org), "staged"] });
      void queryClient.invalidateQueries({ queryKey: queryKeys.metrics(org, ds) });
      void queryClient.invalidateQueries({ queryKey: queryKeys.jobs(org, ds) });
    },
  });
}

export interface UnmergePreview {
  records: string[];
  representative: string;
  remaining: number;
  version?: string;
}

function entitySplitPath(
  org: string,
  ds: string,
  entityId: string,
): `/api/orgs/${string}/datasets/${string}/golden-records/${string}/split` {
  return `/api/orgs/${org}/datasets/${ds}/golden-records/${encodeURIComponent(entityId)}/split`;
}

export function useUnmergePreview(
  org: string,
  ds: string,
  entityId: string,
  selection: ReadonlySet<string>,
  canPreview: boolean,
) {
  const [settled, setSettled] = useState(selection);
  useEffect(() => {
    const timer = setTimeout(() => {
      setSettled(selection);
    }, 175);
    return () => {
      clearTimeout(timer);
    };
  }, [selection]);
  // The planner opens the lake, so wait for a burst of checkbox changes to settle.
  const records = canPreview && settled === selection ? [...selection] : [];
  return useQuery({
    queryKey: [...queryKeys.entity(org, ds, entityId), "split-preview", records],
    queryFn: ({ signal }) =>
      bffFetch(`${entitySplitPath(org, ds, entityId)}/preview`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ records }),
        signal,
      }),
    enabled: records.length > 0,
    retry: false,
  });
}

export interface UnmergeResult {
  status: "applied" | "staged";
  pairs: number;
  apply_job?: string;
}

export function useUnmerge(org: string, ds: string, entityId: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (plan: UnmergePreview) =>
      bffFetch(`${entitySplitPath(org, ds, entityId)}/confirm`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(plan),
      }),
    onSettled: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.entity(org, ds, entityId) });
      void queryClient.invalidateQueries({ queryKey: queryKeys.jobs(org, ds) });
    },
  });
}

/** Steward: exclude (suppress) member records from entity assembly. A per-record
 *  overlay that survives re-ingest (unlike a source tombstone). */
export function useSuppressRecords(org: string, ds: string, entityId: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (records: string[]) => {
      // ONE request for the whole selection. It used to loop, and each call
      // enqueues an `apply_corrections` job that runs a correction pass over
      // the entire corpus — so selecting ten members queued ten full passes to
      // express one decision.
      await bffFetch(`/api/orgs/${org}/datasets/${ds}/records/suppress`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ record_keys: records }),
      });
      return { suppressed: records.length };
    },
    onSettled: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.entity(org, ds, entityId) });
      void queryClient.invalidateQueries({ queryKey: queryKeys.jobs(org, ds) });
    },
  });
}

/** Steward: protect member records — pin them as the surviving master for their
 *  entity, overriding the survivorship policy. A per-record overlay that survives
 *  re-ingest; applied on the read path so it takes effect next correction run. */
export function useProtectRecords(org: string, ds: string, entityId: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (records: string[]) => {
      // ONE request for the whole selection. It used to loop, and each call
      // enqueues an `apply_corrections` job that runs a correction pass over
      // the entire corpus — so selecting ten members queued ten full passes to
      // express one decision.
      await bffFetch(`/api/orgs/${org}/datasets/${ds}/records/protect`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ record_keys: records }),
      });
      return { protected: records.length };
    },
    onSettled: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.entity(org, ds, entityId) });
      void queryClient.invalidateQueries({ queryKey: queryKeys.jobs(org, ds) });
    },
  });
}

/** Steward: delete member records (spec 2.9). Stronger than suppress — the
 *  record leaves its entity, keeps no singleton identity, and its cell data
 *  stops being served. The server 409s a protected record: unprotect first. */
export function useDeleteRecords(org: string, ds: string, entityId: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (records: string[]) => {
      // ONE request for the whole selection — each `apply_now` call enqueues
      // a full-corpus correction pass, so a loop would queue N of them.
      await bffFetch(`/api/orgs/${org}/datasets/${ds}/records/delete`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ record_keys: records }),
      });
      return { deleted: records.length };
    },
    onSettled: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.entity(org, ds, entityId) });
      void queryClient.invalidateQueries({ queryKey: queryKeys.jobs(org, ds) });
      // Delete changes what the cell-data lane serves.
      void queryClient.invalidateQueries({ queryKey: ["org", org, "member-values"] });
    },
  });
}

/** Steward: verify a member row, or one cell of it (spec 2.9). Verification
 *  is read-side metadata: it never changes clustering, and it feeds the
 *  groups verified filter. Pass `attribute` for a cell, omit for the row. */
export function useVerifyRecords(org: string, ds: string, entityId: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({ records, attribute }: { records: string[]; attribute?: string }) => {
      await bffFetch(`/api/orgs/${org}/datasets/${ds}/records/verify`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(
          attribute ? { record_keys: records, attribute } : { record_keys: records },
        ),
      });
      return { verified: records.length };
    },
    onSettled: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.entity(org, ds, entityId) });
      void queryClient.invalidateQueries({ queryKey: queryKeys.jobs(org, ds) });
      // Verification flags ride the member-values lane.
      void queryClient.invalidateQueries({ queryKey: ["org", org, "member-values"] });
    },
  });
}

/** Steward: unmatch a member from its group (spec 2.9) — a durable never-rule
 *  against every current co-member, so the record leaves at the next
 *  reconcile and can never re-attach. Distinct from unmerge, which severs the
 *  current entity only. */
export function useUnmatchRecord(org: string, ds: string, entityId: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (recordKey: string) => {
      await bffFetch(`/api/orgs/${org}/datasets/${ds}/records/unmatch`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ record_key: recordKey }),
      });
      return { unmatched: recordKey };
    },
    onSettled: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.entity(org, ds, entityId) });
      void queryClient.invalidateQueries({ queryKey: queryKeys.jobs(org, ds) });
    },
  });
}

/** Steward: retract a verification (row-level when `attribute` is omitted). */
export function useUnverifyRecords(org: string, ds: string, entityId: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({ records, attribute }: { records: string[]; attribute?: string }) => {
      await bffFetch(`/api/orgs/${org}/datasets/${ds}/records/unverify`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(
          attribute ? { record_keys: records, attribute } : { record_keys: records },
        ),
      });
      return { unverified: records.length };
    },
    onSettled: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.entity(org, ds, entityId) });
      void queryClient.invalidateQueries({ queryKey: queryKeys.jobs(org, ds) });
      void queryClient.invalidateQueries({ queryKey: ["org", org, "member-values"] });
    },
  });
}

declare module "@/lib/api/contract" {
  interface BffResponseOverrides {
    r_e6480a776f8ca710: [`/api/orgs/${string}/datasets/${string}/reviews`, ReviewPage];
    r_8116bd98d20c6ef3: [
      `post /api/orgs/${string}/datasets/${string}/reviews/${string}/resolve`,
      ResolveResult,
    ];
    r_629c62b4049e8472: [
      `post /api/orgs/${string}/datasets/${string}/reviews/bulk-resolve`,
      BulkResult,
    ];
    r_ffea170027794c81: [
      `/api/orgs/${string}/datasets/${string}/staged`,
      { pending_count: number },
    ];
    r_9f7f10e27437f928: [
      `/api/orgs/${string}/datasets/${string}/assertions`,
      { items: AssertionRow[]; next_cursor: string | null },
    ];
    r_7e59921a6d5615c0: [
      `delete /api/orgs/${string}/datasets/${string}/assertions/${string}`,
      ResolveResult,
    ];
    r_c7d9937af47fe871: [
      `/api/orgs/${string}/datasets/${string}/assertions/contradictions`,
      { contradictions: Contradiction[] },
    ];
    r_f4e774288d8626d1: [
      `post /api/orgs/${string}/datasets/${string}/golden-records/${string}/unmerge`,
      UnmergeResult,
    ];
    merge_preview: [
      `post /api/orgs/${string}/datasets/${string}/golden-records/${string}/merge/preview`,
      EntityMergePreview,
    ];
    merge_confirm: [
      `post /api/orgs/${string}/datasets/${string}/golden-records/${string}/merge/confirm`,
      EntityMergeConfirmation,
    ];
    split_preview: [
      `post /api/orgs/${string}/datasets/${string}/golden-records/${string}/split/preview`,
      UnmergePreview,
    ];
    split_confirm: [
      `post /api/orgs/${string}/datasets/${string}/golden-records/${string}/split/confirm`,
      UnmergeResult,
    ];
  }
}
