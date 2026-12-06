"use client";

import { useMutation, useQueries, useQuery, useQueryClient } from "@tanstack/react-query";

import { bffFetch } from "@/lib/api/client";
import type { Binding, DestinationBody, SourceBody } from "@/lib/domain/bindings";
import { queryKeys } from "./keys";

/** A dataset's bindings: its sources in and its destinations out. */
export function useBindings(org: string, ds: string) {
  return useQuery({
    queryKey: queryKeys.bindings(org, ds),
    queryFn: () => bffFetch<Binding[]>(`/api/orgs/${org}/datasets/${ds}/bindings`),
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
      bffFetch<Binding>(`/api/orgs/${org}/datasets/${ds}/bindings`, {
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
      bffFetch<Binding>(
        `/api/orgs/${org}/datasets/${ds}/bindings/${encodeURIComponent(bindingId)}`,
        {
          method: "PATCH",
          headers: { "content-type": "application/json" },
          body: JSON.stringify(patch),
        },
      ),
    onSettled: () => {
      invalidate(queryClient, org, ds);
    },
  });
}

export function useDeleteBinding(org: string, ds: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (bindingId: string) =>
      bffFetch<{ deleted: boolean }>(
        `/api/orgs/${org}/datasets/${ds}/bindings/${encodeURIComponent(bindingId)}`,
        { method: "DELETE" },
      ),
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
        const page = await bffFetch<{ items: LandedReceipt[] }>(
          `/api/orgs/${org}/datasets/${ds}/imports/receipts?source=${encodeURIComponent(source)}&limit=1`,
        );
        return page.items[0] ?? null;
      },
      refetchInterval: 30_000,
    })),
  });
}
