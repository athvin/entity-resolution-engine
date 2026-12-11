"use client";

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import { bffFetch } from "@/lib/api/client";
import { workspaceManualMerge } from "@/lib/api/workspace-prefix";
import { queryKeys } from "./keys";
import type { MergeGroupResult } from "./merge-group";

interface MergeSelection {
  entities: string[];
  survivor: string;
}

interface MergePreview {
  version: string;
  records: number;
  sides: { entity_id: string; records: number }[];
}

function endpoint(org: string, dataset: string) {
  return `/app-api/orgs/${org}/datasets/${dataset}/results/manual-merge` as const;
}

export function useManualMergePreview(
  org: string,
  dataset: string,
  entities: string[],
  survivor: string | null,
  open: boolean,
) {
  return useQuery({
    queryKey: [...queryKeys.ds(org, dataset), "manual-merge", entities, survivor],
    enabled: workspaceManualMerge && open && survivor !== null && entities.includes(survivor),
    retry: false,
    queryFn: () =>
      bffFetch(`${endpoint(org, dataset)}/preview`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ entities, survivor }),
      }),
  });
}

export function useConfirmManualMerge(org: string, dataset: string) {
  const cache = useQueryClient();
  return useMutation({
    mutationFn: (plan: MergeSelection & { version: string }) =>
      bffFetch(`${endpoint(org, dataset)}/confirm`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(plan),
      }),
    onSuccess: () => {
      void cache.invalidateQueries({
        queryKey: [...queryKeys.ds(org, dataset), "golden-records"],
      });
      void cache.invalidateQueries({
        queryKey: [...queryKeys.ds(org, dataset), "entity"],
      });
      void cache.invalidateQueries({
        queryKey: [...queryKeys.org(org), "staged"],
      });
      void cache.invalidateQueries({ queryKey: queryKeys.jobs(org, dataset) });
      void cache.invalidateQueries({
        queryKey: queryKeys.metrics(org, dataset),
      });
    },
  });
}

type WorkspaceManualMerge = `/app-api/orgs/${string}/datasets/${string}/results/manual-merge`;

declare module "@/lib/api/contract" {
  interface BffResponseOverrides {
    workspace_manual_merge_preview: [`post ${WorkspaceManualMerge}/preview`, MergePreview];
    workspace_manual_merge_confirm: [`post ${WorkspaceManualMerge}/confirm`, MergeGroupResult];
  }
}
