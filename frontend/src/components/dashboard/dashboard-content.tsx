"use client";

import { useEffect, type ReactNode } from "react";
import Link from "next/link";
import { useQueryClient } from "@tanstack/react-query";
import { AlertTriangle, CheckCircle2, Circle } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Skeleton } from "@/components/ui/skeleton";
import { FeaturePanel, Percent } from "@/components/ui/feature-panel";
import { PageHeader } from "@/components/ui/page-header";
import { RingGauge } from "@/components/ui/ring-gauge";
import { StatusChip, type StatusTone } from "@/components/ui/status-chip";
import { attributeLabel } from "@/lib/domain/attributes";
import { goldenRecordLabel } from "@/lib/domain/grain";
import { useDashboardJobs, type FirstResolution } from "@/lib/query/dashboard";
import { BffRequestError } from "@/lib/api/client";
import {
  useDataQuality,
  useMetrics,
  useRuns,
  type DataQuality,
  type RunRow,
} from "@/lib/query/hooks";
import { useSubmitJob } from "@/lib/query/steward";
import { useDataset } from "@/lib/query/datasets";
import {
  allowanceStanding,
  onFreePlan,
  useRecordUsage,
  type RecordUsage,
} from "@/lib/query/record-usage";
import { JobRail, RAIL_OWN_LINE } from "@/components/runs/pipeline-rail";
import { RunMorph, runOpenLink } from "@/components/runs/run-morph";
import { FirstResultsCard } from "@/components/dashboard/first-results";
import { ContinueTourCard, useFounderTourUnfinished } from "@/components/tour/continue-tour";
import { isFirstResults } from "@/lib/domain/first-results";
import { queryKeys } from "@/lib/query/keys";
import { useDatasetSlug } from "@/lib/use-dataset-slug";
import { useObservedChange } from "@/lib/use-motion";
import { cn } from "@/lib/utils";
import { jobKindLabel } from "@/lib/domain/run-kinds";

/**
 * One checklist step's mark, in a box that never changes size. A step seen
 * to complete while the dashboard is open marks itself (`mark-in`), as a run
 * rail's station does; a dashboard opened after the fact shows it at rest.
 */
function StepMark({ done, id }: { done: boolean; id: string }) {
  const seen = useObservedChange(done);
  return (
    <span className="mt-0.5 flex size-4 shrink-0 items-center justify-center">
      <span
        key={seen}
        className={cn("flex", seen > 0 && done && "animate-mark-in")}
        data-testid={`onboarding-mark-${id}`}
        data-done={done ? "true" : "false"}
      >
        {done ? (
          <CheckCircle2 className="text-positive size-4" />
        ) : (
          <Circle className="text-muted-foreground size-4" />
        )}
      </span>
    </span>
  );
}

/** The fresh-tenant path (design §5.5's precondition, made a checklist instead
 * of a surprise): deliver files → train → resolve. Renders only while the
 * corpus is empty, and reads progress from real job history. */
function OnboardingChecklist({
  org,
  progress,
}: {
  org: string;
  progress: FirstResolution | undefined;
}) {
  const ds = useDatasetSlug();
  const submit = useSubmitJob(org, ds);
  const {
    delivered = false,
    trained = false,
    precondition_failures: preconditionFailures = 0,
    resolving = false,
  } = progress ?? {};

  const steps = [
    {
      id: "deliver",
      done: delivered,
      label: "Deliver your first files",
      body: (
        <>
          Drop a CSV on each source in{" "}
          <Link href={`/${org}/${ds}/sources`} className="underline underline-offset-2">
            Sources
          </Link>
          . First deliveries land, then matching waits for a model — that&apos;s the plan, not a
          failure.
        </>
      ),
    },
    {
      id: "train",
      done: trained,
      label: "Train the matching model",
      body: (
        <span className="inline-flex flex-wrap items-center gap-2">
          One-time, a couple of minutes on a fresh corpus.
          <Button
            size="sm"
            variant="outline"
            disabled={!delivered || trained || submit.isPending}
            data-testid="onboarding-train"
            onClick={() => {
              submit.mutate({ kind: "train" });
            }}
          >
            Train now
          </Button>
        </span>
      ),
    },
    {
      id: "run",
      done: false,
      label: "Run the first resolution",
      body: (
        <span className="inline-flex flex-wrap items-center gap-2">
          Builds your golden records end to end.
          <Button
            size="sm"
            variant="outline"
            disabled={!trained || resolving || submit.isPending}
            data-testid="onboarding-run"
            onClick={() => {
              submit.mutate({ kind: "run_all_full" });
            }}
          >
            {resolving ? "Resolving…" : "Run full resolution"}
          </Button>
        </span>
      ),
    },
  ];

  return (
    <Card className="border-primary/40" data-testid="onboarding-checklist">
      <CardHeader className="p-4 pb-1 lg:p-6 lg:pb-2">
        <CardTitle className="text-base">Three steps to your first golden records</CardTitle>
      </CardHeader>
      <CardContent className="flex flex-col gap-3 p-4 pt-2 text-sm lg:p-6 lg:pt-2">
        {steps.map((step) => (
          <div key={step.label} className="flex items-start gap-2">
            <StepMark done={step.done} id={step.id} />
            <div>
              <span className="font-medium">{step.label}</span>
              <p className="text-muted-foreground mt-0.5">{step.body}</p>
            </div>
          </div>
        ))}
        {preconditionFailures > 0 && !trained && (
          <p
            className="text-muted-foreground border-t pt-2 text-xs"
            data-testid="precondition-note"
          >
            {preconditionFailures} import{preconditionFailures === 1 ? "" : "s"} delivered and
            waiting on the model — they were not lost.
          </p>
        )}
      </CardContent>
    </Card>
  );
}

/**
 * One figure in the summary: the label, then the number. No box of its own:
 * the row is one statement about the dataset, read left to right.
 */
function Tile({
  label,
  value,
  testId,
  caution = false,
}: {
  label: string;
  value: number | undefined;
  testId: string;
  /** Colours the figure when it is above zero, for the count that is waiting
   * on a person; the label already says what it counts. */
  caution?: boolean;
}) {
  return (
    <div className="flex flex-col lg:flex-row lg:items-baseline lg:gap-x-2.5" data-testid={testId}>
      <span className="text-muted-foreground text-sm">{label}</span>
      {value === undefined ? (
        <Skeleton className="h-6 w-12" />
      ) : (
        // Still when the figure first arrives (motion.md, "Seen while
        // watching"): it used to fade in on every load. A figure that changes
        // while watched shows its new value rising in — the old value, then
        // the new one, never a count between them.
        <TileFigure value={value} className={cn(caution && value > 0 && "text-caution")}>
          {value.toLocaleString()}
        </TileFigure>
      )}
    </div>
  );
}

/**
 * What the dataset came down to: the golden records first and largest, because
 * they are what everything else here exists to produce, and how good the data
 * behind them is. The counts that explain the figure sit in one strip above.
 */
function ResolvedSummary({
  org,
  ds,
  metrics,
  dq,
}: {
  org: string;
  ds: string;
  metrics: ReturnType<typeof useMetrics>["data"];
  dq: DataQuality | undefined;
}) {
  return (
    <FeaturePanel
      aria-label="Resolved records"
      title="Golden records"
      description="One trusted record for each match we found."
      figure={
        <div data-testid="tile-entities">
          {metrics === undefined ? (
            <Skeleton className="h-16 w-32" />
          ) : (
            <TileFigure
              value={metrics.entities}
              className="text-6xl leading-none font-light tracking-tight lg:text-7xl"
            >
              {metrics.entities.toLocaleString()}
            </TileFigure>
          )}
        </div>
      }
      finding={
        metrics !== undefined &&
        metrics.records > 0 && (
          <div className="flex flex-col items-start gap-3">
            <p>
              Built from{" "}
              <strong className="text-brand-ink font-semibold">
                {metrics.records.toLocaleString()} records
              </strong>{" "}
              across your sources.
            </p>
            <Link href={`/${org}/${ds}/records`} className="underline underline-offset-4">
              Browse records
            </Link>
          </div>
        )
      }
    >
      {metrics?.records === 0 ? (
        <p className="text-muted-foreground text-sm">
          Your data quality shows here after the first run.
        </p>
      ) : (
        <dl className="grid grid-cols-2 gap-x-6 gap-y-8 sm:grid-cols-4" data-testid="data-quality">
          <QualityRate
            label="Quality score"
            hint="higher is better"
            value={dq?.dq_score}
            testId="dq-score"
            lead
          />
          <QualityRate label="Junk" hint="lower is better" value={dq?.junk_rate} testId="dq-junk" />
          <QualityRate
            label="Stale"
            hint="lower is better"
            value={dq?.stale_rate}
            testId="dq-stale"
          />
          <QualityRate
            label="Duplicates"
            hint="found and grouped"
            value={dq?.duplicate_rate}
            testId="dq-duplicate"
          />
        </dl>
      )}
    </FeaturePanel>
  );
}

/** The counts behind the golden records, as one strip. */
function CountStrip({
  metrics,
  reviewCount,
}: {
  metrics: ReturnType<typeof useMetrics>["data"];
  reviewCount: number | undefined;
}) {
  return (
    <section
      aria-label="Counts"
      className="bg-card grid grid-cols-2 gap-x-8 gap-y-3 rounded-3xl border px-6 py-3.5 lg:flex lg:items-baseline lg:justify-between lg:rounded-full lg:px-8"
    >
      <Tile label="Records" value={metrics?.records} testId="tile-records" />
      <Tile
        label="Duplicate groups"
        value={metrics?.duplicate_groups}
        testId="tile-duplicate-groups"
      />
      <Tile
        label="Records in groups"
        value={metrics?.records_in_duplicate_groups}
        testId="tile-records-in-groups"
      />
      <Tile label="Open reviews" value={reviewCount} testId="tile-open-reviews" caution />
    </section>
  );
}

/** A tile's figure: at rest on arrival, rising in when it is seen to change. */
function TileFigure({
  value,
  className,
  children,
}: {
  value: number;
  className?: string | false | undefined;
  children: ReactNode;
}) {
  const seen = useObservedChange(value);
  return (
    <div
      key={seen}
      className={cn("text-xl font-semibold tabular-nums", seen > 0 && "animate-rise-in", className)}
      data-testid="tile-figure"
    >
      {children}
    </div>
  );
}

/** A 0..1 fraction as a ring, with what it measures and which way is good. */
function QualityRate({
  label,
  hint,
  value,
  testId,
  lead = false,
}: {
  label: string;
  hint: string;
  value: number | undefined;
  testId: string;
  lead?: boolean;
}) {
  return (
    <div className="flex flex-col-reverse items-center gap-3 text-center" data-testid={testId}>
      <dt className="flex flex-col gap-0.5 text-sm font-medium">
        {label}
        <span className="text-muted-foreground text-xs font-normal">{hint}</span>
      </dt>
      <dd className="flex w-full justify-center">
        {value === undefined ? (
          <Skeleton className="size-32 rounded-full" />
        ) : (
          <RingGauge share={value} quiet={!lead}>
            <TileFigure value={value} className="text-3xl font-light tracking-tight">
              <Percent value={Math.round(value * 100)} />
            </TileFigure>
          </RingGauge>
        )}
      </dd>
    </div>
  );
}

/**
 * How completely each field is filled, emptiest first, since that is the one
 * to act on. Only a thin one takes a colour.
 */
function FieldCompleteness({ dq }: { dq: DataQuality }) {
  const fields = Object.entries(dq.completeness.by_attribute).sort(([, a], [, b]) => a - b);
  return (
    <Card className="p-5 lg:p-7" data-testid="dq-completeness">
      <h2 className="text-lg font-semibold tracking-tight">How complete each field is</h2>
      <p className="text-muted-foreground mt-1 text-sm">
        Emptiest first, since that is where to start.
      </p>
      <div className="mt-5 grid gap-3">
        {fields.map(([attr, frac]) => {
          const thin = frac < THIN_COMPLETENESS;
          return (
            <div
              key={attr}
              className="grid grid-cols-[7rem_1fr_3rem] items-center gap-3 text-sm sm:grid-cols-[9rem_1fr_3rem]"
            >
              <span className="truncate" title={attr}>
                {attributeLabel(attr)}
              </span>
              <span className="bg-muted h-2.5 overflow-hidden rounded-full">
                <span
                  className={cn(
                    "block h-full rounded-full bg-linear-to-r",
                    thin ? "from-caution/40 to-caution" : "from-brand/30 to-brand",
                  )}
                  style={{ width: `${String(Math.round(frac * 100))}%` }}
                />
              </span>
              {/* A thin field is said by the bar's length and the figure; the
                  caution colour repeats it on both. */}
              <span
                className={cn(
                  "text-right tabular-nums",
                  thin ? "text-caution font-medium" : "text-muted-foreground",
                )}
              >
                {Math.round(frac * 100)}%
              </span>
            </div>
          );
        })}
      </div>
    </Card>
  );
}

function describeRun(run: RunRow): string {
  const mode = typeof run.mode === "string" ? run.mode : "run";
  const status = typeof run.status === "string" ? run.status : "unknown";
  const started = typeof run.started_at === "string" ? run.started_at : undefined;
  const finished = typeof run.ended_at === "string" ? run.ended_at : undefined;
  let duration = "";
  if (started && finished) {
    const seconds = Math.round((Date.parse(finished) - Date.parse(started)) / 1000);
    if (Number.isFinite(seconds) && seconds >= 0) duration = ` in ${String(seconds)}s`;
  }
  return `${mode}, ${status}${duration}`;
}

/** Below this share of filled values a field is called thin. */
const THIN_COMPLETENESS = 0.6;

interface Nudge {
  text: string;
  tone: StatusTone;
  /** The state in one word, for the chip. */
  label: string;
  /** Where the nudge is acted on, under the dataset. */
  to: "reviews" | "runs" | "";
  /** An org-level destination instead, when the fix is not the dataset's. */
  href?: string;
  cta: string;
}

function nudges(
  reviewCount: number | undefined,
  lastError: string | null | undefined,
  usage: RecordUsage | undefined,
  org: string,
): Nudge[] {
  const items: Nudge[] = [];
  // The record allowance first: a refused import blocks everything after it.
  const standing = usage ? allowanceStanding(usage) : null;
  if (standing === "refusing") {
    items.push({
      text:
        usage && onFreePlan(usage)
          ? `New records are refused: the free plan's ${(usage.allowance ?? 0).toLocaleString("en-US")} records are used`
          : "New records are refused: your record allowance and its buffer are used",
      tone: "negative",
      label: "refused",
      href: `/${org}/settings/usage`,
      to: "",
      cta: "See usage",
    });
  } else if (standing === "over" && usage?.limit != null) {
    items.push({
      text: `Over your record allowance — new records are accepted up to ${usage.limit.toLocaleString("en-US")}`,
      tone: "caution",
      label: "over allowance",
      href: `/${org}/settings/usage`,
      to: "",
      cta: "See usage",
    });
  }
  if (reviewCount !== undefined && reviewCount > 0) {
    items.push({
      text:
        reviewCount >= 500
          ? "500+ reviews waiting"
          : `${String(reviewCount)} review${reviewCount === 1 ? "" : "s"} waiting`,
      tone: "caution",
      label: "needs you",
      to: "reviews",
      cta: "Review",
    });
  }
  if (lastError != null) {
    items.push({
      text: `The last job failed (${lastError})`,
      tone: "negative",
      label: "failed",
      to: "runs",
      cta: "Open runs",
    });
  }
  return items;
}

export function DashboardContent({ org }: { org: string }) {
  const ds = useDatasetSlug();
  const dataset = useDataset(org, ds);
  const metrics = useMetrics(org, ds);
  const runs = useRuns(org, ds);
  const jobs = useDashboardJobs(org, ds);
  const recordUsage = useRecordUsage(org);
  const dq = useDataQuality(org, ds);
  const founderTour = useFounderTourUnfinished(org);
  const reviewCount = metrics.data?.open_reviews;
  // Which job is in flight: `undefined` until the jobs have loaded, `null` for
  // none. So a job seen to START moves the strip in, and a dashboard opened
  // with one already running shows it at rest.
  const activeJobSeen = useObservedChange(jobs ? (jobs.active_job?.id ?? null) : undefined);
  // Eagerly refresh the ledger and metrics when Rust reports a new resolving job.
  const resolvedSeen = useObservedChange(jobs?.last_resolution);
  const queryClient = useQueryClient();
  useEffect(() => {
    if (resolvedSeen === 0) return;
    void queryClient.invalidateQueries({ queryKey: queryKeys.metrics(org, ds) });
    void queryClient.invalidateQueries({ queryKey: queryKeys.runs(org, ds) });
    void queryClient.invalidateQueries({ queryKey: queryKeys.dataQuality(org, ds) });
  }, [resolvedSeen, queryClient, org, ds]);
  // The checklist's last state: the first results. Watched arriving, its bars
  // grow; arrived at later, it is still (motion.md, "Seen while watching").
  const firstResults =
    metrics.data && runs.data
      ? isFirstResults(metrics.data.records, runs.data, resolvedSeen > 0)
      : undefined;
  const firstResultsSeen = useObservedChange(firstResults);

  if (metrics.error instanceof BffRequestError && metrics.error.error.code === "lake_unavailable") {
    return (
      <div className="flex min-h-[50dvh] flex-col items-center justify-center gap-3 text-center">
        <AlertTriangle className="text-muted-foreground size-8" />
        <p className="font-medium">This workspace&apos;s data lake is unreachable right now.</p>
        <p className="text-muted-foreground text-sm">
          The control plane is up, but reads against the lake failed. Retrying automatically.
        </p>
      </div>
    );
  }

  const activeJob = jobs?.active_job;
  const lastRun = runs.data?.[0];
  const attention = nudges(reviewCount, jobs?.last_error, recordUsage.data, org);

  return (
    <div
      className="mx-auto flex w-full max-w-6xl min-w-0 flex-col gap-4 lg:gap-6"
      data-testid="dashboard"
    >
      <PageHeader
        // The dataset's grain is the one fact about it that frames every
        // number below: these are counts of accounts, or of people (#1612).
        fact={
          dataset.data && (
            <span data-testid="dataset-grain">{goldenRecordLabel(dataset.data.entity_type)}</span>
          )
        }
        title="Dashboard"
        description="What your data looks like after the last update, and what needs you."
        actions={
          metrics.data?.snapshot !== undefined && (
            <span className="text-muted-foreground text-xs" data-testid="snapshot-indicator">
              snapshot {metrics.data.snapshot}
            </span>
          )
        }
      />

      {/* First on the page: what is waiting on a person comes before what the
          data looks like. */}
      {attention.length > 0 && (
        <section aria-label="Needs attention" data-testid="attention-nudges">
          <Card className="flex flex-col px-4 text-sm">
            {attention.map((item) => (
              <div
                key={item.text}
                className="flex flex-wrap items-center gap-x-3 gap-y-1 border-t py-2.5 first:border-t-0"
              >
                <StatusChip tone={item.tone}>{item.label}</StatusChip>
                <span className="min-w-0 flex-1">{item.text}</span>
                <Link
                  href={item.href ?? `/${org}/${ds}/${item.to}`}
                  className="text-brand-ink font-medium underline-offset-4 hover:underline"
                >
                  {item.cta}
                </Link>
              </div>
            ))}
          </Card>
        </section>
      )}

      <CountStrip metrics={metrics.data} reviewCount={reviewCount} />

      <ResolvedSummary org={org} ds={ds} metrics={metrics.data} dq={dq.data} />

      {/* Where the checklist was, so the results take its place rather than
          arriving somewhere else on the page. */}
      {firstResults && metrics.data ? (
        <FirstResultsCard org={org} ds={ds} metrics={metrics.data} watched={firstResultsSeen > 0} />
      ) : (
        metrics.data?.records === 0 &&
        // While a founder's tour is unfinished it is the one set of
        // instructions here (#1406); the checklist returns once it is done.
        (founderTour ? (
          <ContinueTourCard org={org} />
        ) : (
          <OnboardingChecklist org={org} progress={jobs?.first_resolution} />
        ))
      )}

      {(metrics.data?.records ?? 0) > 0 && dq.data && <FieldCompleteness dq={dq.data} />}

      {activeJob && (
        // The strip arrives only when a job is seen to start while the
        // dashboard is open, a state change the reader may not have made from
        // this tab. A dashboard opened with a job already running shows it at
        // rest (motion.md, "Seen while watching"), which also keeps it out of
        // the axe sweep's way: it used to rise in whenever the jobs query
        // landed, which could be the moment the sweep sampled.
        //
        // It moves without fading: it carries muted text (Trap 3).
        //
        // A watch link into the run's page, whose header it opens into (#1351).
        <Link
          key={activeJob.id}
          href={`/${org}/${ds}/runs/${activeJob.id}`}
          {...runOpenLink(activeJob.id)}
          data-testid="active-job-strip-link"
        >
          <RunMorph jobId={activeJob.id}>
            <Card
              className={cn(activeJobSeen > 0 && "animate-rise-in")}
              data-testid="active-job-strip"
            >
              <CardContent className="flex flex-wrap items-center gap-3 p-4 text-sm">
                <span className="font-medium" title={activeJob.kind}>
                  {jobKindLabel(activeJob.kind)}
                </span>
                <JobRail org={org} ds={ds} job={activeJob} className={RAIL_OWN_LINE} />
                <span className="text-muted-foreground ml-auto shrink-0 text-xs">Watch</span>
              </CardContent>
            </Card>
          </RunMorph>
        </Link>
      )}

      <div
        className="flex flex-wrap items-baseline gap-x-3 gap-y-1 px-2 text-sm"
        data-testid="last-run-strip"
      >
        <h2 className="font-semibold">Last run</h2>
        {runs.isPending ? (
          <Skeleton className="h-5 w-64" />
        ) : lastRun ? (
          <span>{describeRun(lastRun)}</span>
        ) : (
          <span className="text-muted-foreground">
            No runs yet — import data and train a model to get started.
          </span>
        )}
      </div>
    </div>
  );
}
