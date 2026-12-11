"use client";

import { keepPreviousData, useQuery } from "@tanstack/react-query";

import { bffFetch } from "@/lib/api/client";

/** One golden field of one previewed entity, under the active config and the
 * draft. Mirrors er-server's `SurvivorshipPreviewField`. */
export interface SurvivorshipPreviewField {
  column: string;
  attribute: string;
  current_value: string | null;
  proposed_value: string | null;
  current_source: string | null;
  proposed_source: string | null;
  current_rule: string | null;
  proposed_rule: string | null;
  changed: boolean;
}

export interface SurvivorshipPreviewEntity {
  entity_id: string;
  members: number;
  changed: boolean;
  fields: SurvivorshipPreviewField[];
}

/** `POST …/survivorship/preview`. */
export interface SurvivorshipPreview {
  snapshot: number;
  sampled: number;
  changed_entities: number;
  changed_fields: number;
  entities: SurvivorshipPreviewEntity[];
}

/**
 * The draft's survivorship over a sample of real golden records (#1616).
 *
 * A query keyed on the draft document itself rather than a mutation: every
 * reorder or rule change is a new key, the previous answer stays on screen
 * while the next one is fetched (`keepPreviousData`), and returning to an
 * earlier draft is served from the cache. Edits here are clicks, not
 * keystrokes, so there is nothing to debounce.
 */
export function useSurvivorshipPreview(org: string, ds: string, yaml: string | null, sample = 8) {
  return useQuery({
    queryKey: ["survivorship-preview", org, ds, sample, yaml],
    enabled: yaml !== null,
    placeholderData: keepPreviousData,
    retry: false,
    queryFn: () =>
      bffFetch(`/api/orgs/${org}/datasets/${ds}/survivorship/preview`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ yaml, sample }),
      }),
  });
}

declare module "@/lib/api/contract" {
  interface BffResponseOverrides {
    r_10724cebff60de44: [
      `post /api/orgs/${string}/datasets/${string}/survivorship/preview`,
      SurvivorshipPreview,
    ];
  }
}
