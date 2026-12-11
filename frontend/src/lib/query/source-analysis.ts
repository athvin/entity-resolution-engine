import { useMutation } from "@tanstack/react-query";

import { bffFetch } from "@/lib/api/client";
import { workspaceApiPrefix } from "@/lib/api/workspace-prefix";
import type { SourceSample } from "@/lib/source-analysis/sample";

/** A column proposed for a role (record key, change time). */
export interface AnalysisColumn {
  column: string;
  /** 0–1. */
  confidence: number;
  reason: string;
  /** `profile` when the statistics alone support it; `model` when the model
   * added or confirmed it. */
  basis: "profile" | "model";
}

export interface AnalysisMapping {
  attribute: string;
  column: string;
  confidence: number;
  reason: string;
  basis: "profile" | "model";
}

/** A cleanup rule in the config's own transform shape (`{"op": "trim"}`). */
export interface AnalysisCleanup {
  attribute: string;
  rule: { op: string } & Record<string, unknown>;
  reason: string;
}

export interface AnalysisGrain {
  code: "finer_grain" | "repeating_grain" | "grain_mismatch";
  message: string;
  evidence: string[];
  confidence: number;
  basis: "profile" | "model";
}

export interface AnalysisFinding {
  code: string;
  severity: string;
  column_name: string | null;
  message: string;
  blocking: boolean;
}

/** Why the model's reading is or is not merged in. */
export type AiStatus = "answered" | "off" | "no_key" | "abstained" | "failed";

/** `POST …/source-analysis`: a proposal, never applied (#1614). */
export interface SourceAnalysis {
  source: string | null;
  entity_type: string;
  profile_run_id: string | null;
  row_count: number;
  ai_status: AiStatus;
  ai_detail: string | null;
  model: string | null;
  record_key: AnalysisColumn[];
  updated_at: AnalysisColumn[];
  mappings: AnalysisMapping[];
  cleanup: AnalysisCleanup[];
  grain: AnalysisGrain[];
  findings: AnalysisFinding[];
}

/** Either a delivered source by name, or a sample profiled in the browser. */
export type SourceAnalysisInput = { source: string } | { sample: SourceSample };

/** Analyse a source. A mutation, not a query: it may spend a model call, so it
 * runs when a person asks and never on a refetch. */
export function useSourceAnalysis(org: string, ds: string) {
  return useMutation({
    mutationFn: (input: SourceAnalysisInput) =>
      bffFetch(`${workspaceApiPrefix}/orgs/${org}/datasets/${ds}/sources/analysis`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(input),
      }),
  });
}

declare module "@/lib/api/contract" {
  interface BffResponseOverrides {
    r_9f5b608e61dcbf75: [
      `post /api/orgs/${string}/datasets/${string}/sources/analysis`,
      SourceAnalysis,
    ];
  }
}
