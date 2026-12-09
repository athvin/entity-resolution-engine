"use client";

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { ulid } from "ulidx";

import { bffFetch } from "@/lib/api/client";
import { workspaceApiPrefix } from "@/lib/api/workspace-prefix";
import type { components } from "@/lib/api/schema";
import { queryKeys } from "./keys";

export interface ScheduleRow {
  id: string;
  kind: string;
  cron: string;
  enabled: boolean;
  source: string;
  last_enqueued_at: string | null;
  /**
   * What the schedule's job runs with — a pull's connection, object, source
   * and mode; a profile's subject. er-server serves only the keys the kind's
   * job reads, never a credential (#1648).
   */
  params: Record<string, unknown>;
}

type SourcesPayload = components["schemas"]["ConfiguredSources"];

export function useSchedules(org: string, ds: string) {
  return useQuery({
    queryKey: queryKeys.schedules(org, ds),
    queryFn: () => bffFetch<ScheduleRow[]>(`/api/orgs/${org}/datasets/${ds}/schedules`),
  });
}

export function useCreateSchedule(org: string, ds: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: {
      kind: string;
      cron: string;
      params?: Record<string, string> | undefined;
    }) =>
      bffFetch<unknown>(`/api/orgs/${org}/datasets/${ds}/schedules`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(body),
      }),
    onSettled: () => void queryClient.invalidateQueries({ queryKey: queryKeys.schedules(org, ds) }),
  });
}

export function useDeleteSchedule(org: string, ds: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (scheduleId: string) =>
      bffFetch<unknown>(`/api/orgs/${org}/datasets/${ds}/schedules/${scheduleId}`, {
        method: "DELETE",
      }),
    onSettled: () => void queryClient.invalidateQueries({ queryKey: queryKeys.schedules(org, ds) }),
  });
}

export function useToggleSchedule(org: string, ds: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ scheduleId, enabled }: { scheduleId: string; enabled: boolean }) =>
      bffFetch<unknown>(`/api/orgs/${org}/datasets/${ds}/schedules/${scheduleId}`, {
        method: "PATCH",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ enabled }),
      }),
    // Control-plane write: optimistic flip, rollback on failure.
    onMutate: async ({ scheduleId, enabled }) => {
      const key = queryKeys.schedules(org, ds);
      await queryClient.cancelQueries({ queryKey: key });
      const previous = queryClient.getQueryData<ScheduleRow[]>(key);
      queryClient.setQueryData<ScheduleRow[]>(key, (rows) =>
        (rows ?? []).map((row) => (row.id === scheduleId ? { ...row, enabled } : row)),
      );
      return { previous };
    },
    onError: (_error, _vars, context) => {
      if (context?.previous) {
        queryClient.setQueryData(queryKeys.schedules(org, ds), context.previous);
      }
    },
    onSettled: () => void queryClient.invalidateQueries({ queryKey: queryKeys.schedules(org, ds) }),
  });
}

export function useSources(org: string, ds: string, enabled = true) {
  return useQuery({
    queryKey: queryKeys.sources(org, ds),
    queryFn: () =>
      bffFetch<SourcesPayload>(`${workspaceApiPrefix}/orgs/${org}/datasets/${ds}/sources`),
    enabled,
  });
}

export interface ImportResult {
  job: { id: string };
  batch_id?: string;
}

export function useImportFile(org: string, ds: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({ source, file }: { source: string; file: File }) => {
      const body = new FormData();
      body.set("file", file);
      return bffFetch<ImportResult>(
        `${workspaceApiPrefix}/orgs/${org}/datasets/${ds}/imports?source=${encodeURIComponent(source)}`,
        { method: "POST", body },
      );
    },
    onSettled: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.jobs(org, ds) });
    },
  });
}

export function useSubmitJob(org: string, ds: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: { kind: string; params?: Record<string, unknown> }) =>
      bffFetch<{ id: string }>(`/api/orgs/${org}/datasets/${ds}/jobs/submit`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ ...body, intent: ulid().toLowerCase() }),
      }),
    onSettled: () => void queryClient.invalidateQueries({ queryKey: queryKeys.jobs(org, ds) }),
  });
}
