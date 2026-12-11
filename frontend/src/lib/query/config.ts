"use client";

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import { bffFetch } from "@/lib/api/client";
import type { components } from "@/lib/api/schema";
import { workspaceApiPrefix } from "@/lib/api/workspace-prefix";
import { parseConfig, type Thresholds } from "@/lib/domain/config";
import { useDatasets } from "./datasets";
import { queryKeys } from "./keys";

export interface ConfigVersionRow {
  version: number;
  config_hash: string;
  state: "draft" | "published";
  tier: string | null;
  created_by: string;
  created_at: string;
  published_at: string | null;
}

export interface ConfigVersionDetail extends ConfigVersionRow {
  yaml: string;
}

export interface PublishResult {
  org: string;
  version: number;
  tier: string | null;
  changed_blocks: string[];
  jobs_enqueued: string[];
  published_by?: string;
  /**
   * What the latest profile says about the config that just went live —
   * advice, never a refusal.
   *
   * Optional because an older backend does not send it, and because the server
   * sends `[]` for "nothing has profiled this corpus" as well as for "measured,
   * nothing to say". Both render as no advisories, which is correct: the
   * difference belongs on the profile screen, not in a publish toast.
   */
  advisories?: string[];
}

/** The whole config family: active, the version list, and each version.
 * Exported so `config-ai.ts` invalidates the SAME key rather than a parallel
 * one that would leave the version history card stale after an AI draft. */
export const configKey = (org: string, ds: string) => ["org", org, "ds", ds, "config"] as const;

export function useActiveConfig(org: string, ds: string) {
  return useQuery({
    queryKey: [...configKey(org, ds), "active"],
    queryFn: () => bffFetch(`${workspaceApiPrefix}/orgs/${org}/datasets/${ds}/config`),
  });
}

/**
 * The dataset's published thresholds, from its active config: `null` while it
 * loads, or when the config does not parse or declares none. The review
 * screen's band scale reads these, so the numbers it shows are the ones the
 * engine is actually using.
 */
export function useActiveThresholds(org: string, ds: string): Thresholds | null {
  const { data } = useActiveConfig(org, ds);
  if (!data?.yaml) return null;
  try {
    return parseConfig(data.yaml).thresholds;
  } catch {
    return null;
  }
}

/** The workspace switcher already has the entity type for each dataset. */
export function useOrgEntityType(org: string, ds: string): "person" | "account" {
  const { data } = useDatasets(org);
  return data?.find((dataset) => dataset.name === ds)?.entity_type ?? "person";
}

export function useConfigVersions(org: string, ds: string) {
  return useQuery({
    queryKey: [...configKey(org, ds), "versions"],
    queryFn: () => bffFetch(`/api/orgs/${org}/datasets/${ds}/config/versions`),
  });
}

export function useConfigVersion(org: string, ds: string, version: number | null) {
  return useQuery({
    queryKey: [...configKey(org, ds), "version", version],
    queryFn: () => bffFetch(`/api/orgs/${org}/datasets/${ds}/config/versions/${String(version)}`),
    enabled: version !== null,
  });
}

export function useCreateDraft(org: string, ds: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (yaml: string) =>
      bffFetch(`/api/orgs/${org}/datasets/${ds}/config/versions`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ yaml }),
      }),
    onSettled: () => void queryClient.invalidateQueries({ queryKey: configKey(org, ds) }),
  });
}

export function useSaveSourceDraft(org: string, ds: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (source: components["schemas"]["SourceDraftIn"]) =>
      bffFetch(`${workspaceApiPrefix}/orgs/${org}/datasets/${ds}/sources/drafts`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(source),
      }),
    onSettled: () => void queryClient.invalidateQueries({ queryKey: configKey(org, ds) }),
  });
}

export function useActivateSource(org: string, ds: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ key, body }: { key: string; body: FormData }) =>
      bffFetch(`${workspaceApiPrefix}/orgs/${org}/datasets/${ds}/sources/activations`, {
        method: "POST",
        headers: { "idempotency-key": key },
        body,
      }),
    onSettled: () => {
      void queryClient.invalidateQueries({ queryKey: configKey(org, ds) });
      void queryClient.invalidateQueries({ queryKey: queryKeys.dataset(org, ds) });
      void queryClient.invalidateQueries({ queryKey: queryKeys.jobs(org, ds) });
      void queryClient.invalidateQueries({ queryKey: queryKeys.sources(org, ds) });
    },
  });
}

export function usePublish(org: string, ds: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (version: number) =>
      bffFetch(`/api/orgs/${org}/datasets/${ds}/config/versions/${String(version)}/publish`, {
        method: "POST",
      }),
    onSettled: () => {
      void queryClient.invalidateQueries({ queryKey: configKey(org, ds) });
      void queryClient.invalidateQueries({ queryKey: queryKeys.dataset(org, ds) });
      void queryClient.invalidateQueries({ queryKey: queryKeys.jobs(org, ds) });
      void queryClient.invalidateQueries({ queryKey: queryKeys.sources(org, ds) });
    },
  });
}

declare module "@/lib/api/contract" {
  interface BffResponseOverrides {
    r_f1092d07cbe3fc53: [`/api/orgs/${string}/datasets/${string}/config`, ConfigVersionDetail];
    r_e2f34dafa25f714a: [
      `/api/orgs/${string}/datasets/${string}/config/versions`,
      ConfigVersionRow[],
    ];
    r_952b0d7be292139b: [
      `/api/orgs/${string}/datasets/${string}/config/versions/${string}`,
      ConfigVersionDetail,
    ];
    r_9249c747cb49204b: [
      `post /api/orgs/${string}/datasets/${string}/config/versions`,
      { version: number },
    ];
    r_023ab184e3569ead: [
      `post /api/orgs/${string}/datasets/${string}/sources/drafts`,
      components["schemas"]["ConfigDraftCreated"],
    ];
    r_39c5178b2d4e463c: [
      `post /api/orgs/${string}/datasets/${string}/sources/activations`,
      components["schemas"]["SourceActivationReceipt"],
    ];
    r_d2af6eeb172df22b: [
      `post /api/orgs/${string}/datasets/${string}/config/versions/${string}/publish`,
      PublishResult,
    ];
  }
}
