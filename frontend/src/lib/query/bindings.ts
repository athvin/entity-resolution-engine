"use client";

import {
  keepPreviousData,
  useMutation,
  useQueries,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";

import { bffFetch } from "@/lib/api/client";
import {
  deliveryInFlight,
  type Binding,
  type DeliveryQueued,
  type DeliveryRow,
  type DestinationBody,
  type SourceBody,
} from "@/lib/domain/bindings";
import { queryKeys } from "./keys";

/**
 * A dataset's bindings: its sources in and its destinations out.
 *
 * Polled, because a destination's `last_delivery` changes with nobody
 * pressing anything: a run succeeds and its delivery follows. Thirty
 * seconds at rest, the receipts' interval; three while a delivery is on its
 * way, so its outcome lands while the reader is still looking.
 */
export function useBindings(org: string, ds: string) {
  return useQuery({
    queryKey: queryKeys.bindings(org, ds),
    queryFn: () => bffFetch(`/api/orgs/${org}/datasets/${ds}/bindings`),
    refetchInterval: (query) => (deliveryInFlight(query.state.data) ? 3_000 : 30_000),
  });
}

/**
 * One destination's delivery journal, newest first, read only while it is
 * open. `stamp` is the destination's last-delivery summary: when a poll moves
 * it, the journal is read again, and the rows already shown stay until the
 * new ones arrive.
 */
export function useDeliveries(
  org: string,
  ds: string,
  bindingId: string,
  { enabled, stamp }: { enabled: boolean; stamp: string },
) {
  return useQuery({
    queryKey: [...queryKeys.deliveries(org, ds, bindingId), stamp],
    queryFn: () =>
      bffFetch(
        `/api/orgs/${org}/datasets/${ds}/bindings/${encodeURIComponent(bindingId)}/deliveries?limit=20`,
      ),
    enabled,
    placeholderData: keepPreviousData,
  });
}

const SETTLED = new Set(["succeeded", "failed", "canceled"]);

/** How long a hand-started delivery is followed before the poll takes over. */
const FOLLOW_MS = 10 * 60_000;

/**
 * Deliver now, or retry (`{"run_id"}`): queue a `deliver` job, then follow it
 * until it settles, so the destination reads as delivering for exactly as
 * long as the job runs. The journal does not move until the job starts, so
 * the 202 alone would leave the old outcome on screen.
 *
 * Resolves with the settled job, in any state: a delivery that failed is a
 * journal entry, read from the destination's summary, not an error here.
 * Rejects only when er-server refuses the request — no succeeded run yet
 * (409), an unknown run (404).
 */
export function useDeliver(org: string, ds: string, bindingId: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (body: { run_id?: string }) => {
      const queued = await bffFetch(
        `/api/orgs/${org}/datasets/${ds}/bindings/${encodeURIComponent(bindingId)}/deliveries`,
        {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify(body),
        },
      );
      void queryClient.invalidateQueries({ queryKey: queryKeys.jobs(org, ds) });
      const until = Date.now() + FOLLOW_MS;
      for (;;) {
        await new Promise((resolve) => setTimeout(resolve, 1_500));
        const job = await bffFetch(
          `/api/orgs/${org}/datasets/${ds}/jobs/${encodeURIComponent(queued.job_id)}`,
        ).catch(() => null);
        if ((job && SETTLED.has(job.state)) || Date.now() > until) return job;
      }
    },
    onSettled: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.bindings(org, ds) });
      void queryClient.invalidateQueries({ queryKey: queryKeys.jobs(org, ds) });
    },
  });
}

function invalidate(queryClient: ReturnType<typeof useQueryClient>, org: string, ds: string) {
  void queryClient.invalidateQueries({ queryKey: queryKeys.bindings(org, ds) });
  // A source on a cron owns an `extract` schedule, written and removed with
  // it on er-server, so the Schedules screen's list changes too.
  void queryClient.invalidateQueries({ queryKey: queryKeys.schedules(org, ds) });
}

export function useCreateBinding(org: string, ds: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: SourceBody | DestinationBody) =>
      bffFetch(`/api/orgs/${org}/datasets/${ds}/bindings`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(body),
      }),
    onSettled: () => {
      invalidate(queryClient, org, ds);
    },
  });
}

export function useUpdateBinding(org: string, ds: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ bindingId, patch }: { bindingId: string; patch: Record<string, unknown> }) =>
      bffFetch(`/api/orgs/${org}/datasets/${ds}/bindings/${encodeURIComponent(bindingId)}`, {
        method: "PATCH",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(patch),
      }),
    onSettled: () => {
      invalidate(queryClient, org, ds);
    },
  });
}

export function useDeleteBinding(org: string, ds: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (bindingId: string) =>
      bffFetch(`/api/orgs/${org}/datasets/${ds}/bindings/${encodeURIComponent(bindingId)}`, {
        method: "DELETE",
      }),
    onSettled: () => {
      invalidate(queryClient, org, ds);
    },
  });
}

/** One delivery receipt, the fields the Pipeline's "last landed" line reads. */
export interface LandedReceipt {
  id: string;
  source_system: string;
  new_count: number;
  changed_count: number;
  unchanged_count: number;
  tombstone_count: number;
  created_at: string;
}

/**
 * Each source's newest delivery receipt, one request per source.
 *
 * Polled, because what it reports happens with nobody pressing anything: a
 * pull lands on its cron, and a reader watching the pipeline should see it
 * land. Thirty seconds, the receipts panel's own interval.
 */
export function useLatestReceipts(org: string, ds: string, sources: readonly string[]) {
  return useQueries({
    queries: sources.map((source) => ({
      queryKey: queryKeys.sourceReceipt(org, ds, source),
      queryFn: async () => {
        const page = await bffFetch(
          `/api/orgs/${org}/datasets/${ds}/imports/receipts?source=${encodeURIComponent(source)}&limit=1`,
        );
        return page.items[0] ?? null;
      },
      refetchInterval: 30_000,
    })),
  });
}

declare module "@/lib/api/contract" {
  interface BffResponseOverrides {
    r_02f8b9ef29d493d4: [`/api/orgs/${string}/datasets/${string}/bindings`, Binding[]];
    r_f25b2504d371f7e9: [
      `/api/orgs/${string}/datasets/${string}/bindings/${string}/deliveries`,
      DeliveryRow[],
    ];
    r_6a3dbc0deb56a867: [
      `post /api/orgs/${string}/datasets/${string}/bindings/${string}/deliveries`,
      DeliveryQueued,
    ];
    r_0a940608855e46b5: [`post /api/orgs/${string}/datasets/${string}/bindings`, Binding];
    r_c37aba4bfabfa801: [
      `patch /api/orgs/${string}/datasets/${string}/bindings/${string}`,
      Binding,
    ];
    r_e35c44d33b283f45: [
      `delete /api/orgs/${string}/datasets/${string}/bindings/${string}`,
      { deleted: boolean },
    ];
  }
}
