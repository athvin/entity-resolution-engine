"use client";

import { useEffect, useRef } from "react";
import { useInfiniteQuery, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import { arrowFetch, bffFetch } from "@/lib/api/client";
import { workspaceApiPrefix } from "@/lib/api/workspace-prefix";
import type { components } from "@/lib/api/schema";
import type { TaskFacts } from "@/lib/domain/task-facts";
import type { AcctGoldenRecord } from "@/lib/entities/bindings/AcctGoldenRecord";
import type { GoldenRecord as PersonGoldenRecord } from "@/lib/entities/bindings/GoldenRecord";
import { decodeGoldenTable } from "@/lib/entities/golden-page";
import { queryKeys } from "./keys";

export interface Metrics {
  records: number;
  entities: number;
  duplicate_groups: number;
  records_in_duplicate_groups: number;
  open_reviews: number;
  snapshot?: number;
}

export interface DataQuality {
  dq_score: number;
  completeness: { overall: number; by_attribute: Record<string, number> };
  junk_rate: number;
  stale_rate: number;
  duplicate_rate: number;
  records: number;
  entities: number;
  stale_days: number;
  snapshot?: number;
}

export type RunRow = components["schemas"]["RunItem"] & { [key: string]: unknown };

/**
 * One golden record as the read API serves it — a superset over both entity
 * types, derived from the generated entity bindings so the column set stays in
 * lock-step with the schema. A given row carries only its entity type's
 * projection (person *or* account), so every attribute is optional; `id`
 * is always present. Render through the entity-type attribute selectors
 * (`goldenAttributes`/`displayName`), not these fields directly.
 */
export type GoldenRecord = Partial<PersonGoldenRecord> & Partial<AcctGoldenRecord> & { id: string };

export interface GoldenPage {
  items: GoldenRecord[];
  snapshot: number;
  next_cursor: string | null;
}

export interface EntityMember {
  source_system: string;
  source_record_id: string;
  record_key: string;
  assigned_at?: string;
  run_id?: string;
  /** Steward overlays (2.9): protected members cannot be deleted, unmatched
   *  or mass-merged as a non-master; verified marks a steward-confirmed row. */
  protected?: boolean;
  verified?: boolean;
}

export interface LineageRow {
  attribute: string;
  record_key: string;
  source_system: string;
  source_record_id: string;
  rule: string;
}

export interface EntityEvent {
  id: string;
  seq: number;
  run_id: string;
  event_type: string;
  details: unknown;
  occurred_at: string;
}

export interface EntityDetail {
  golden: GoldenRecord;
  members: EntityMember[];
  lineage: LineageRow[];
  events: EntityEvent[];
}

export interface JobRow {
  id: string;
  kind: string;
  state: string;
  error_class: string | null;
  attempt: number;
  // No `progress`, deliberately. er-server never sent one: per-step progress is
  // the task ledger (`useJobTasks`). The field was declared here, fabricated
  // by the Playwright mock, and threw `undefined is not an object` on the run
  // page, the runs list and the dashboard against every real backend while all
  // three were green in the mock tier. Its last readers moved to the ledger
  // (#1345), so it is gone: a new reader is now a compile error.
}

export const ACTIVE_JOB_STATES = new Set([
  "queued",
  "dispatching",
  "running",
  "retrying",
  "canceling",
]);

export interface SessionInfo {
  user: { id: string; email: string; displayName: string; isSuperAdmin: boolean };
  memberships: { org: string; role: "viewer" | "steward" | "admin" }[];
  impersonating: { org: string; role: "viewer" | "steward" | "admin"; expiresAt: string } | null;
}

export function useSession() {
  return useQuery({
    queryKey: queryKeys.session(),
    queryFn: () => bffFetch(`${workspaceApiPrefix}/auth/session`),
    staleTime: 60_000,
  });
}

/** The effective role inside `org` — mirrors the BFF's requireOrgAccess exactly. */
export function effectiveRole(
  session: SessionInfo | undefined,
  org: string,
): "viewer" | "steward" | "admin" | null {
  if (!session) return null;
  if (session.impersonating && session.user.isSuperAdmin) {
    return session.impersonating.org === org ? session.impersonating.role : null;
  }
  const membership = session.memberships.find((m) => m.org === org);
  if (membership) return membership.role;
  return session.user.isSuperAdmin ? "admin" : null;
}

export function useMetrics(org: string, ds: string) {
  return useQuery({
    queryKey: queryKeys.metrics(org, ds),
    queryFn: () => bffFetch(`${workspaceApiPrefix}/orgs/${org}/datasets/${ds}/metrics`),
    refetchInterval: 30_000,
  });
}

export function useDataQuality(org: string, ds: string) {
  return useQuery({
    queryKey: queryKeys.dataQuality(org, ds),
    queryFn: () => bffFetch(`/api/orgs/${org}/datasets/${ds}/data-quality`),
    refetchInterval: 30_000,
  });
}

export function useRuns(org: string, ds: string) {
  return useQuery({
    queryKey: queryKeys.runs(org, ds),
    queryFn: () => bffFetch(`/api/orgs/${org}/datasets/${ds}/runs`),
    refetchInterval: 30_000,
  });
}

export function useJobs(org: string, ds: string, enabled = true) {
  return useQuery({
    queryKey: queryKeys.jobs(org, ds),
    enabled,
    queryFn: () => bffFetch(`/api/orgs/${org}/datasets/${ds}/jobs?limit=20`),
    // Poll fast while anything is in flight; settle down when quiet.
    refetchInterval: (query) =>
      (query.state.data ?? []).some((job) => ACTIVE_JOB_STATES.has(job.state)) ? 1_500 : 30_000,
  });
}

/**
 * Fetch one golden-records page from a BFF path and decode its Arrow IPC body in
 * place through the generated reader (person or account, by the schema's
 * `er.relation`). The snapshot + next cursor ride response headers. Shared by the
 * records browser, the command palette, campaign segment previews and the
 * mass-update id walk so every consumer decodes the one binary wire identically.
 */
export async function fetchGoldenPage(path: string): Promise<GoldenPage> {
  const page = await arrowFetch(path);
  return {
    items: decodeGoldenTable(page.table),
    snapshot: page.snapshot ?? 0,
    next_cursor: page.nextCursor,
  };
}

export function useGoldenRecords(org: string, ds: string, q: string) {
  return useInfiniteQuery({
    queryKey: queryKeys.goldenRecords(org, ds, q),
    queryFn: ({ pageParam }): Promise<GoldenPage> => {
      const params = new URLSearchParams({ limit: "100" });
      if (q) params.set("q", q);
      if (pageParam) params.set("cursor", pageParam);
      return fetchGoldenPage(`/api/orgs/${org}/datasets/${ds}/golden-records?${params.toString()}`);
    },
    initialPageParam: "",
    getNextPageParam: (last) => last.next_cursor ?? undefined,
  });
}

export function useEntityDetail(org: string, ds: string, entityId: string, enabled = true) {
  return useQuery({
    queryKey: queryKeys.entity(org, ds, entityId),
    queryFn: () => bffFetch(`/api/orgs/${org}/datasets/${ds}/golden-records/${entityId}`),
    enabled: enabled && entityId !== "",
  });
}

export function useJob(org: string, ds: string, jobId: string) {
  const queryClient = useQueryClient();
  return useQuery({
    queryKey: queryKeys.job(org, ds, jobId),
    queryFn: () => bffFetch(`/api/orgs/${org}/datasets/${ds}/jobs/${jobId}`),
    // The same row the runs page and the dashboard already hold. Seeded from
    // their list, the run page renders its header in the navigation's first
    // commit instead of a skeleton, which is what lets a "watch" link's card
    // pair with it and morph (#1351). It is read again at once all the same.
    initialData: () =>
      queryClient.getQueryData<JobRow[]>(queryKeys.jobs(org, ds))?.find((row) => row.id === jobId),
    initialDataUpdatedAt: () => queryClient.getQueryState(queryKeys.jobs(org, ds))?.dataUpdatedAt,
    refetchInterval: (query) =>
      query.state.data && ACTIVE_JOB_STATES.has(query.state.data.state) ? 1_500 : false,
  });
}

/**
 * One try of one task, as the ledger records it
 * (batch-orchestration-design §4.2).
 *
 * This is the per-stage progress `JobRow.progress` was shaped for and never
 * had a producer for. It has one now — but it is a SEPARATE read rather than a
 * field on the job, because a job has one row and a run has one row per task
 * per try, and collapsing the second into the first is what made the old
 * fabricated shape possible.
 */
export interface TaskRow {
  id: string;
  task_id: string;
  kind: string;
  state: string;
  try_number: number;
  /** `null` once the try is archived; `true` for the current one. */
  live: boolean | null;
  archived_reason: string | null;
  error_class: string | null;
  error_detail: string | null;
  resource_class: string | null;
  launches: number;
  max_tries: number;
  started_at: string | null;
  finished_at: string | null;
  /**
   * The rest of the BFF's narrowed row (`lib/domain/task-facts.ts`,
   * `LedgerTask`). Optional so a fixture written before them still type-checks;
   * the route always sends them.
   */
  escalated_from?: string | null;
  outcome?: string | null;
  termination_reason?: string | null;
  scheduled_at?: string | null;
  queued_at?: string | null;
  /** What the task reported about its own work, allowlisted by the BFF. */
  facts?: TaskFacts;
}

/**
 * `jobActive` gates the polling, and it has to come from the JOB rather than
 * from the tasks themselves.
 *
 * Keying the interval off task states instead looks equivalent and is not: a
 * task row only leaves an active state when something moves it, so any backend
 * that reports a running task without advancing it — the Playwright mock
 * derives its ledger from the job row and never settles a running one — gets
 * polled every 1.5s forever, on every job page, for the length of the test
 * run. That showed up as unrelated specs timing out under the extra load.
 */
export function useJobTasks(org: string, ds: string, jobId: string, jobActive: boolean) {
  const query = useQuery({
    queryKey: queryKeys.jobTasks(org, ds, jobId),
    queryFn: () =>
      bffFetch(`/api/orgs/${org}/datasets/${ds}/jobs/${jobId}/tasks`).then((r) => r.tasks),
    // Poll for as long as the JOB can move, empty ledger included. This used to
    // stop when no task was active, and a queued job has no tasks at all (the
    // server writes the ledger when it plans the job at dispatch), so a page
    // opened on a queued job never saw its steps appear once it started.
    refetchInterval: jobActive ? 3_000 : false,
  });
  // One last read when the job stops: the poll that saw it running may have
  // caught its final task one state short of where it ended.
  const { refetch } = query;
  const wasActive = useRef(jobActive);
  useEffect(() => {
    if (wasActive.current && !jobActive) void refetch();
    wasActive.current = jobActive;
  }, [jobActive, refetch]);
  return query;
}

/**
 * Clear one task so it re-runs, without re-running the job (§5.4).
 *
 * The CLOSURE is the server's: it clears the named task plus everything
 * downstream, because re-running a stage without re-running what consumed it
 * would leave the lake describing two different runs. The caller names one
 * task; the confirm copy says what that means.
 */
export function useClearTask(org: string, ds: string, jobId: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (taskId: string) =>
      bffFetch(
        `/api/orgs/${org}/datasets/${ds}/jobs/${jobId}/tasks/${encodeURIComponent(taskId)}/clear`,
        { method: "POST" },
      ),
    onSettled: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.jobTasks(org, ds, jobId) });
      void queryClient.invalidateQueries({ queryKey: queryKeys.job(org, ds, jobId) });
      void queryClient.invalidateQueries({ queryKey: queryKeys.jobs(org, ds) });
    },
  });
}

export function useJobAction(org: string, ds: string, jobId: string, action: "cancel" | "resume") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: () =>
      bffFetch(`/api/orgs/${org}/datasets/${ds}/jobs/${jobId}/${action}`, {
        method: "POST",
      }),
    onSettled: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.job(org, ds, jobId) });
      void queryClient.invalidateQueries({ queryKey: queryKeys.jobs(org, ds) });
    },
  });
}

declare module "@/lib/api/contract" {
  interface BffResponseOverrides {
    r_692b6b2cf9e8dd47: [`/api/auth/session`, SessionInfo];
    r_1af1569495d581de: [`/api/orgs/${string}/datasets/${string}/metrics`, Metrics];
    r_c44f2f16dd59b9f4: [`/api/orgs/${string}/datasets/${string}/data-quality`, DataQuality];
    r_077c8a5ec413e0cf: [`/api/orgs/${string}/datasets/${string}/runs`, RunRow[]];
    r_cec258a7e93bd7fd: [`/api/orgs/${string}/datasets/${string}/jobs`, JobRow[]];
    r_7c2252816a06c16a: [
      `/api/orgs/${string}/datasets/${string}/jobs/${string}/tasks`,
      { tasks: TaskRow[] },
    ];
    r_77957ed40b5cc1eb: [
      `post /api/orgs/${string}/datasets/${string}/jobs/${string}/tasks/${string}/clear`,
      { cleared: string[] },
    ];
  }
}
