"use client";

import { useQuery } from "@tanstack/react-query";

import { bffFetch } from "@/lib/api/client";
import { workspaceDashboard } from "@/lib/api/workspace-prefix";
import { ACTIVE_JOB_STATES, useJobs, type JobRow } from "./hooks";
import { queryKeys } from "./keys";

export interface FirstResolution {
  delivered: boolean;
  trained: boolean;
  resolving: boolean;
  precondition_failures: number;
}

interface DashboardJobs {
  active_job: JobRow | null;
  last_resolution: string | null;
  last_error: string | null;
  first_resolution: FirstResolution;
}

const RESOLVING_KINDS = new Set([
  "run_all_full",
  "run_all_incremental",
  "correct",
  "apply_corrections",
]);

function summarizeLegacyJobs(jobs: JobRow[]): DashboardJobs {
  const active = jobs.find((job) => ACTIVE_JOB_STATES.has(job.state));
  const resolved = jobs.find((job) => job.state === "succeeded" && RESOLVING_KINDS.has(job.kind));
  const finished = jobs.find((job) => ["failed", "succeeded", "canceled"].includes(job.state));
  return {
    active_job: active ?? null,
    last_resolution: resolved?.id ?? null,
    last_error: finished?.state === "failed" ? (finished.error_class ?? "unknown") : null,
    first_resolution: {
      delivered: jobs.some((job) => job.kind === "run_all_incremental"),
      trained: jobs.some((job) => job.kind === "train" && job.state === "succeeded"),
      resolving: jobs.some(
        (job) => job.kind === "run_all_full" && ACTIVE_JOB_STATES.has(job.state),
      ),
      precondition_failures: jobs.filter((job) => job.error_class === "precondition").length,
    },
  };
}

export function useDashboardJobs(org: string, ds: string): DashboardJobs | undefined {
  const legacy = useJobs(org, ds, !workspaceDashboard);
  const native = useQuery({
    queryKey: [...queryKeys.jobs(org, ds), "dashboard"],
    enabled: workspaceDashboard,
    queryFn: () =>
      bffFetch(
        `/app-api/orgs/${encodeURIComponent(org)}/datasets/${encodeURIComponent(ds)}/dashboard/jobs`,
      ),
    refetchInterval: ({ state }) => (state.data?.active_job ? 1_500 : 30_000),
  });
  return workspaceDashboard ? native.data : legacy.data && summarizeLegacyJobs(legacy.data);
}

declare module "@/lib/api/contract" {
  interface BffResponseOverrides {
    dashboard_jobs: [`/app-api/orgs/${string}/datasets/${string}/dashboard/jobs`, DashboardJobs];
  }
}
