"use client";

import { useQuery } from "@tanstack/react-query";
import { bffFetch } from "@/lib/api/client";
import type { components } from "@/lib/api/schema";
import { prefetchedWorkspaceStaleTime, workspaceApiPrefix } from "@/lib/api/workspace-prefix";
import { queryKeys } from "./keys";

type SourcesPayload = components["schemas"]["ConfiguredSources"];

export function useSources(org: string, ds: string, enabled = true) {
  return useQuery({
    queryKey: queryKeys.sources(org, ds),
    queryFn: () =>
      bffFetch<SourcesPayload>(`${workspaceApiPrefix}/orgs/${org}/datasets/${ds}/sources`),
    enabled,
    staleTime: prefetchedWorkspaceStaleTime,
  });
}
