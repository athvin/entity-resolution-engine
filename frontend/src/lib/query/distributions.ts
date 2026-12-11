"use client";

import { useQuery } from "@tanstack/react-query";

import { bffFetch } from "@/lib/api/client";
import type { Distributions } from "@/lib/domain/distributions";
import { queryKeys } from "./keys";

/**
 * The full score histogram and the cluster sizes at the latest snapshot
 * (#1523). Two grouped counts over the lake, so it is cheap enough to read
 * when a page opens; a minute of staleness matches the metrics beside it.
 */
export function useDistributions(org: string, ds: string) {
  return useQuery({
    queryKey: queryKeys.distributions(org, ds),
    queryFn: () => bffFetch(`/api/orgs/${org}/datasets/${ds}/distributions`),
    staleTime: 60_000,
  });
}

declare module "@/lib/api/contract" {
  interface BffResponseOverrides {
    r_50fe08050e42fb42: [`/api/orgs/${string}/datasets/${string}/distributions`, Distributions];
  }
}
