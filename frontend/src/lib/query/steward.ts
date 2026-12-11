"use client";

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { ulid } from "ulidx";

import { bffFetch } from "@/lib/api/client";
import { workspaceApiPrefix } from "@/lib/api/workspace-prefix";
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

export { useSources } from "./sources";

export function useSchedules(org: string, ds: string) {
  return useQuery({
    queryKey: queryKeys.schedules(org, ds),
    queryFn: () => bffFetch(`/api/orgs/${org}/datasets/${ds}/schedules`),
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
      bffFetch(`/api/orgs/${org}/datasets/${ds}/schedules`, {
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
      bffFetch(`/api/orgs/${org}/datasets/${ds}/schedules/${scheduleId}`, {
        method: "DELETE",
      }),
    onSettled: () => void queryClient.invalidateQueries({ queryKey: queryKeys.schedules(org, ds) }),
  });
}

export function useToggleSchedule(org: string, ds: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ scheduleId, enabled }: { scheduleId: string; enabled: boolean }) =>
      bffFetch(`/api/orgs/${org}/datasets/${ds}/schedules/${scheduleId}`, {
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
      return bffFetch(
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
      bffFetch(`/api/orgs/${org}/datasets/${ds}/jobs/submit`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ ...body, intent: ulid().toLowerCase() }),
      }),
    onSettled: () => void queryClient.invalidateQueries({ queryKey: queryKeys.jobs(org, ds) }),
  });
}

declare module "@/lib/api/contract" {
  interface BffResponseOverrides {
    r_db00c9cee0b93029: [`/api/orgs/${string}/datasets/${string}/schedules`, ScheduleRow[]];
    r_15f241a565b2d068: [`post /api/orgs/${string}/datasets/${string}/imports`, ImportResult];
    r_8635910ff78dbcd0: [`post /api/orgs/${string}/datasets/${string}/jobs/submit`, { id: string }];
  }
}
