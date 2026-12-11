"use client";

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import { bffFetch } from "@/lib/api/client";
import type { ViewDefinition, ViewSurface } from "@/lib/views/define";
import { queryKeys } from "./keys";

export interface SavedView {
  id: string;
  org: string;
  surface: string;
  name: string;
  definition: ViewDefinition;
  created_by?: string;
  createdBy?: string;
}

export function useSavedViews(org: string, ds: string, surface: ViewSurface) {
  return useQuery({
    queryKey: queryKeys.savedViews(org, ds, surface),
    queryFn: () => bffFetch(`/api/orgs/${org}/datasets/${ds}/views?surface=${surface}`),
  });
}

export function useSaveView(org: string, ds: string, surface: ViewSurface) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (input: { name: string; definition: ViewDefinition }) =>
      bffFetch(`/api/orgs/${org}/datasets/${ds}/views`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ surface, ...input }),
      }),
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: queryKeys.savedViews(org, ds, surface) });
    },
  });
}

export function useDeleteView(org: string, ds: string, surface: ViewSurface) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (viewId: string) =>
      bffFetch(`/api/orgs/${org}/datasets/${ds}/views/${encodeURIComponent(viewId)}`, {
        method: "DELETE",
      }),
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: queryKeys.savedViews(org, ds, surface) });
    },
  });
}

declare module "@/lib/api/contract" {
  interface BffResponseOverrides {
    r_6d7bb5dd3a0e2f7c: [`/api/orgs/${string}/datasets/${string}/views`, SavedView[]];
    r_5563b2daf8589229: [`post /api/orgs/${string}/datasets/${string}/views`, SavedView];
    r_a7d635633104ac98: [
      `delete /api/orgs/${string}/datasets/${string}/views/${string}`,
      { deleted: string },
    ];
  }
}
