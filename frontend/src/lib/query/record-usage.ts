import { useQuery } from "@tanstack/react-query";

import { bffFetch } from "@/lib/api/client";
import { workspaceApiPrefix } from "@/lib/api/workspace-prefix";
import { queryKeys } from "./keys";

/** One dataset's share of the org's connected records. */
export interface DatasetRecordUsage {
  name: string;
  records: number;
  /** The founder tour's sample (#1787): its records count toward the org's
   * only past the bundled sample's size. */
  sample?: boolean;
  /** The lake snapshot counted; null for a dataset with no lake yet. */
  snapshot: number | null;
}

/** `GET /v1/orgs/{org}/usage` (er-server `OrgUsage`), through the BFF. */
export interface RecordUsage {
  unit: "records";
  /** Records that count against the allowance: every dataset's, less `exempt`. */
  records: number;
  /** The tour's sample records left out of `records` (#1787), up to the
   * bundled sample's size. Zero without a sample. */
  exempt?: number;
  /**
   * `free`: the free plan (#1619), whose allowance is held exactly — no soft
   * buffer, so `limit` equals `allowance`. Null: an operator-set allowance, or none.
   */
  plan: "free" | null;
  /** Null is unlimited. */
  allowance: number | null;
  remaining: number | null;
  /** Records above the allowance: inside the soft buffer, still accepted. */
  over_allowance: boolean;
  /** Where new deliveries start to be refused; null when unlimited. */
  limit: number | null;
  /** At or past the limit: new deliveries are refused with 402. */
  at_limit: boolean;
  datasets: DatasetRecordUsage[];
}

/** Where an org stands against its allowance, in one word for the UI. */
export type AllowanceStanding = "unlimited" | "within" | "over" | "refusing";

export function allowanceStanding(usage: RecordUsage): AllowanceStanding {
  if (usage.allowance === null) return "unlimited";
  if (usage.at_limit) return "refusing";
  if (usage.over_allowance) return "over";
  return "within";
}

/** True on the free plan: the copy names the plan and how to upgrade. */
export function onFreePlan(usage: RecordUsage): boolean {
  return usage.plan === "free" && usage.allowance !== null;
}

export function useRecordUsage(org: string, enabled = true) {
  return useQuery({
    queryKey: [...queryKeys.org(org), "record-usage"],
    queryFn: () => bffFetch(`${workspaceApiPrefix}/orgs/${org}/record-usage`),
    // Counted from every dataset's lake: cheap to show, not free to compute.
    enabled,
    staleTime: 60_000,
  });
}

declare module "@/lib/api/contract" {
  interface BffResponseOverrides {
    r_4957adc6734e6e46: [`/api/orgs/${string}/record-usage`, RecordUsage];
  }
}
