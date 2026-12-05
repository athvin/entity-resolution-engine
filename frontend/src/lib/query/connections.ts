"use client";

import { useQuery } from "@tanstack/react-query";

import { bffFetch } from "@/lib/api/client";
import type { components } from "@/lib/api/schema";
import { queryKeys } from "./keys";

/** One Salesforce connection as er-server lists it: never its credentials. */
export type ConnectionRow = components["schemas"]["SalesforceConnectionItem"];

/** The org's active Salesforce connections. Org-scoped, like the connection. */
export function useConnections(org: string, enabled = true) {
  return useQuery({
    queryKey: queryKeys.connections(org),
    queryFn: () => bffFetch<ConnectionRow[]>(`/api/orgs/${org}/connections`),
    enabled,
  });
}
