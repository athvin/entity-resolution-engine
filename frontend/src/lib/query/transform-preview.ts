"use client";

import { keepPreviousData, useQuery } from "@tanstack/react-query";

import { bffFetch } from "@/lib/api/client";

/** One standardized column of a previewed value. */
export interface TransformPreviewColumn {
  column: string;
  value: string | null;
}

/** One distinct raw value and what the draft's rules make of it. Mirrors
 * er-server's `TransformPreviewValue`. */
export interface TransformPreviewValue {
  raw: string | null;
  records: number;
  example_record_id: string;
  steps: (string | null)[];
  final_value: string | null;
  standardized: TransformPreviewColumn[];
}

/** `POST …/transforms/preview`. */
export interface TransformPreview {
  snapshot: number;
  source: string;
  attribute: string;
  column: string;
  rules: Record<string, unknown>[];
  records: number;
  distinct_values: number;
  values: TransformPreviewValue[];
}

/**
 * A draft's cleanup rules over a source's real raw values (#1615).
 *
 * Keyed on the draft itself, like the survivorship preview: each edit is a new
 * key, the previous answer stays on screen while the next is fetched, and the
 * caller debounces the draft because rule parameters are typed.
 */
export function useTransformPreview(
  org: string,
  ds: string,
  input: { yaml: string; source: string; attribute: string } | null,
  sample = 20,
) {
  return useQuery({
    queryKey: ["transform-preview", org, ds, sample, input?.source, input?.attribute, input?.yaml],
    enabled: input !== null,
    placeholderData: keepPreviousData,
    retry: false,
    queryFn: () =>
      bffFetch(`/api/orgs/${org}/datasets/${ds}/transforms/preview`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ ...input, sample }),
      }),
  });
}

declare module "@/lib/api/contract" {
  interface BffResponseOverrides {
    r_96c87c125a30e583: [
      `post /api/orgs/${string}/datasets/${string}/transforms/preview`,
      TransformPreview,
    ];
  }
}
