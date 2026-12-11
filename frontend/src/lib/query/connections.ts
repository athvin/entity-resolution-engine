"use client";

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import { bffFetch } from "@/lib/api/client";
import type { AwsPrincipal, Connection, ConnectionBody } from "@/lib/domain/connections";
import { queryKeys } from "./keys";

/** One connection as er-server lists it, every provider: never its credentials. */
export type ConnectionRow = Connection;

/** The org's active connections. Org-scoped, like the connection. */
export function useConnections(org: string, enabled = true) {
  return useQuery({
    queryKey: queryKeys.connections(org),
    queryFn: () => bffFetch(`/api/orgs/${org}/connections`),
    enabled,
  });
}

/**
 * Who an S3 connection's role must trust (#1662). Deployment configuration,
 * so it does not change under a session: read once, and not retried when
 * the deployment answers that it has none, because asking again will not
 * make one.
 */
export function useAwsPrincipal(org: string, enabled = true) {
  return useQuery({
    queryKey: queryKeys.awsPrincipal(org),
    queryFn: () => bffFetch(`/api/orgs/${org}/connections/aws-principal`),
    enabled,
    staleTime: Infinity,
    retry: false,
  });
}

function path(org: string, connectionId: string): string {
  return `/api/orgs/${org}/connections/${encodeURIComponent(connectionId)}`;
}

export function useCreateConnection(org: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: ConnectionBody) =>
      bffFetch(`/api/orgs/${org}/connections`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(body),
      }),
    onSettled: () => void queryClient.invalidateQueries({ queryKey: queryKeys.connections(org) }),
  });
}

/**
 * Test a connection. The outcome is recorded on the connection as its health,
 * so the list is read again rather than patched by hand: the row then says
 * what er-server stored, timestamp included.
 */
export function useTestConnection(org: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (connectionId: string) =>
      bffFetch(`${path(org, connectionId)}/test`, { method: "POST" }),
    onSettled: () => void queryClient.invalidateQueries({ queryKey: queryKeys.connections(org) }),
  });
}

export function useDeleteConnection(org: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (connectionId: string) => bffFetch(path(org, connectionId), { method: "DELETE" }),
    onSettled: () => void queryClient.invalidateQueries({ queryKey: queryKeys.connections(org) }),
  });
}

declare module "@/lib/api/contract" {
  interface BffResponseOverrides {
    r_7bc2140088aa7cc2: [`/api/orgs/${string}/connections`, ConnectionRow[]];
    r_f4e83c1239d7b412: [`/api/orgs/${string}/connections/aws-principal`, AwsPrincipal];
    r_bb046b364402adb0: [`post /api/orgs/${string}/connections`, ConnectionRow];
  }
}
