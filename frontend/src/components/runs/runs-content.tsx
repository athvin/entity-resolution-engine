"use client";

import { useState } from "react";
import Link from "next/link";
import { useRouter } from "next/navigation";
import { Play } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Skeleton } from "@/components/ui/skeleton";
import { effectiveRole, useJobs, useRuns, useSession, type RunRow } from "@/lib/query/hooks";
import { RunMorph, runOpenLink } from "@/components/runs/run-morph";
import { useSubmitJob } from "@/lib/query/steward";
import { JobRail } from "./pipeline-rail";
import { RunCost } from "./run-cost";
import { useConfigSegments } from "@/lib/query/blocking";
import { jobKindLabel, RUN_KINDS } from "@/lib/domain/run-kinds";
import { JobStateChip } from "@/components/ui/status-chip";
import { PageHeader } from "@/components/ui/page-header";
import { useDatasetSlug } from "@/lib/use-dataset-slug";

const ROLE_RANK = { viewer: 0, steward: 1, admin: 2 } as const;

const ACTIVE = new Set(["queued", "dispatching", "running", "retrying", "canceling"]);

/** Kept under its old name for the screens that import it from here. */
export const StateChip = JobStateChip;

function duration(run: RunRow): string {
  if (typeof run.started_at !== "string" || typeof run.ended_at !== "string") return "—";
  const seconds = Math.round((Date.parse(run.ended_at) - Date.parse(run.started_at)) / 1000);
  return Number.isFinite(seconds) && seconds >= 0 ? `${String(seconds)}s` : "—";
}

/** Runs & jobs monitor (design §5.4), read-only in M2 plus cancel/resume on detail. */
export function RunsContent({ org }: { org: string }) {
  const ds = useDatasetSlug();
  const jobs = useJobs(org, ds);
  const runs = useRuns(org, ds);
  const session = useSession();
  const submit = useSubmitJob(org, ds);
  const router = useRouter();
  const [kindOpen, setKindOpen] = useState(false);
  const [submitError, setSubmitError] = useState<string | null>(null);
  // The config's `segments:` block — named slices a run may be restricted to.
  // The job carries the NAME; the predicate is looked up in the org's own
  // published config server-side, so no SQL ever travels in a request.
  const segments = useConfigSegments(org, ds);
  const [segment, setSegment] = useState("");
  const activeJob = (jobs.data ?? []).find((job) => ACTIVE.has(job.state));
  const role = effectiveRole(session.data, org);
  const isSteward = role !== null && ROLE_RANK[role] >= ROLE_RANK.steward;

  function startRun(kind: string, params: Record<string, unknown>) {
    setKindOpen(false);
    setSubmitError(null);
    // A correction pass re-clusters from the existing edge set rather than
    // scoring, so a segment would restrict nothing — offering it there would
    // imply a scoping that does not happen.
    const scoped = segment && kind !== "correct" ? { ...params, segment } : params;
    submit.mutate(
      { kind, params: scoped },
      {
        onSuccess: (result) => {
          router.push(`/${org}/${ds}/runs/${result.id}`);
        },
        onError: () => {
          setSubmitError("could not start the run — the org may already have one in flight");
        },
      },
    );
  }

  return (
    <div
      className="mx-auto flex w-full max-w-6xl min-w-0 flex-col gap-4 lg:gap-6"
      data-testid="runs-page"
    >
      <PageHeader
        title="Runs"
        description="Each update, step by step, from reading your sources to rebuilding the golden records."
        actions={
          <>
            {isSteward && (segments.data?.length ?? 0) > 0 && (
              <label className="flex items-center gap-1.5 text-sm">
                <span className="text-muted-foreground">Scope</span>
                <select
                  className="border-input bg-background focus-visible:ring-ring h-8 rounded-md border px-2 text-sm focus-visible:ring-2 focus-visible:outline-none"
                  value={segment}
                  data-testid="run-segment"
                  onChange={(e) => {
                    setSegment(e.target.value);
                  }}
                >
                  <option value="">Whole corpus</option>
                  {(segments.data ?? []).map((choice) => (
                    <option key={choice.name} value={choice.name} title={choice.predicate}>
                      {choice.name}
                    </option>
                  ))}
                </select>
              </label>
            )}
            {isSteward && (
              <span className="relative inline-flex">
                {/* Split button: the common kind on the left, the rest behind the caret. */}
                <Button
                  size="sm"
                  disabled={submit.isPending || activeJob !== undefined}
                  title={
                    activeJob ? "a job is already in flight for this workspace" : "start a run now"
                  }
                  onClick={() => {
                    startRun("run_all_incremental", {});
                  }}
                  className="rounded-r-none"
                  data-er-action="run.start"
                  data-testid="run-now"
                >
                  <Play /> {submit.isPending ? "Starting…" : "Run now"}
                </Button>
                <Button
                  size="sm"
                  variant="default"
                  aria-label="Choose what to run"
                  aria-expanded={kindOpen}
                  disabled={submit.isPending || activeJob !== undefined}
                  onClick={() => {
                    setKindOpen((open) => !open);
                  }}
                  className="border-primary-foreground/20 rounded-l-none border-l px-2"
                  data-testid="run-now-more"
                >
                  ▾
                </Button>
                {kindOpen && (
                  <div
                    className="bg-background absolute top-full right-0 z-20 mt-1 w-52 overflow-hidden rounded-md border shadow-lg"
                    data-testid="run-now-menu"
                  >
                    {RUN_KINDS.map((entry) => (
                      <button
                        key={entry.kind}
                        type="button"
                        className="hover:bg-accent block w-full px-3 py-2 text-left text-sm"
                        onClick={() => {
                          startRun(entry.kind, entry.params);
                        }}
                        data-testid={`run-kind-${entry.kind}`}
                      >
                        {entry.label}
                      </button>
                    ))}
                  </div>
                )}
              </span>
            )}
            <Link
              href={`/${org}/${ds}/runs/schedules`}
              className="text-muted-foreground text-sm underline-offset-2 hover:underline"
              data-testid="schedules-link"
            >
              Schedules
            </Link>
          </>
        }
      />

      {submitError && (
        <p className="text-negative text-sm" role="alert" data-testid="run-now-error">
          {submitError}
        </p>
      )}

      {activeJob && (
        // Opens into the run page's header (#1351): a watch link, so this is
        // the one way onto that page that morphs.
        <Link
          href={`/${org}/${ds}/runs/${activeJob.id}`}
          {...runOpenLink(activeJob.id)}
          data-testid="active-job-link"
        >
          <RunMorph jobId={activeJob.id}>
            <Card className="border-primary/40">
              <CardContent className="flex flex-wrap items-center gap-3 p-4 text-sm">
                <span className="font-medium" title={activeJob.kind}>
                  {jobKindLabel(activeJob.kind)}
                </span>
                <StateChip state={activeJob.state} />
                <JobRail org={org} ds={ds} job={activeJob} />
                <span className="text-muted-foreground text-xs">watch →</span>
              </CardContent>
            </Card>
          </RunMorph>
        </Link>
      )}

      {isSteward && <RunCost org={org} />}

      <Card data-testid="jobs-table" data-tour="run-status">
        <CardHeader className="p-4 pb-1 lg:p-6 lg:pb-2">
          <CardTitle className="text-muted-foreground text-xs font-medium tracking-wide uppercase">
            Jobs
          </CardTitle>
        </CardHeader>
        <CardContent className="overflow-x-auto p-4 pt-2 lg:p-6 lg:pt-2">
          {jobs.isPending ? (
            <Skeleton className="h-32 w-full" />
          ) : (jobs.data ?? []).length === 0 ? (
            <p className="text-muted-foreground text-sm">No jobs yet.</p>
          ) : (
            <table className="w-full min-w-[36rem] text-sm">
              <thead>
                <tr className="text-muted-foreground border-b text-left text-xs uppercase">
                  <th className="py-1.5 pr-4 font-medium">Kind</th>
                  <th className="py-1.5 pr-4 font-medium">State</th>
                  <th className="py-1.5 pr-4 font-medium">Attempt</th>
                  <th className="py-1.5 pr-4 font-medium">Failure</th>
                  <th className="py-1.5 font-medium">Job</th>
                </tr>
              </thead>
              <tbody>
                {(jobs.data ?? []).map((job) => (
                  <tr key={job.id} className="border-b last:border-0">
                    <td className="py-2 pr-4 font-medium" title={job.kind}>
                      {jobKindLabel(job.kind)}
                    </td>
                    <td className="py-2 pr-4">
                      <StateChip state={job.state} />
                    </td>
                    <td className="text-muted-foreground py-2 pr-4">
                      {job.attempt}/{(job as { max_attempts?: number }).max_attempts ?? "—"}
                    </td>
                    <td className="text-muted-foreground py-2 pr-4 text-xs">
                      {job.error_class ?? "—"}
                    </td>
                    <td className="py-2">
                      <Link
                        href={`/${org}/${ds}/runs/${job.id}`}
                        className="font-mono text-xs underline-offset-2 hover:underline"
                      >
                        {job.id.slice(-8)}
                      </Link>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </CardContent>
      </Card>

      <Card data-testid="runs-table" data-tour="latest-run">
        <CardHeader className="p-4 pb-1 lg:p-6 lg:pb-2">
          <CardTitle className="text-muted-foreground text-xs font-medium tracking-wide uppercase">
            Run history (lake)
          </CardTitle>
        </CardHeader>
        <CardContent className="overflow-x-auto p-4 pt-2 lg:p-6 lg:pt-2">
          {runs.isPending ? (
            <Skeleton className="h-24 w-full" />
          ) : (runs.data ?? []).length === 0 ? (
            <p className="text-muted-foreground text-sm">
              No runs yet — import data and train a model to get started.
            </p>
          ) : (
            <table className="w-full min-w-[36rem] text-sm">
              <thead>
                <tr className="text-muted-foreground border-b text-left text-xs uppercase">
                  <th className="py-1.5 pr-4 font-medium">Mode</th>
                  <th className="py-1.5 pr-4 font-medium">Status</th>
                  <th className="py-1.5 pr-4 font-medium">Duration</th>
                  <th className="py-1.5 pr-4 font-medium">Auto-merged</th>
                  <th className="py-1.5 pr-4 font-medium">Model</th>
                  <th className="py-1.5 font-medium">Reason</th>
                </tr>
              </thead>
              <tbody>
                {(runs.data ?? []).map((run) => (
                  <tr key={run.id} className="border-b last:border-0">
                    <td className="py-2 pr-4 font-medium">{run.mode ?? "—"}</td>
                    <td className="py-2 pr-4">
                      <StateChip state={run.status ?? "unknown"} />
                    </td>
                    <td className="text-muted-foreground py-2 pr-4">{duration(run)}</td>
                    <td
                      className="text-muted-foreground py-2 pr-4 tabular-nums"
                      data-testid="run-automerge"
                    >
                      {typeof run.auto_merged_pairs === "number"
                        ? run.auto_merged_pairs.toLocaleString()
                        : "—"}
                    </td>
                    <td className="text-muted-foreground py-2 pr-4 font-mono text-xs">
                      {run.model_version ?? "—"}
                    </td>
                    <td className="text-muted-foreground py-2 text-xs">
                      {run.rebuild_reason ?? "—"}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </CardContent>
      </Card>
    </div>
  );
}
