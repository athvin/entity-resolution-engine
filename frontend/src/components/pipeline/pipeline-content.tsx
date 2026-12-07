"use client";

import { useMemo, useState } from "react";
import Link from "next/link";
import { ArrowDown, ArrowRight, Cable } from "lucide-react";

import { DestinationsPanel, type DestinationForm } from "@/components/pipeline/destinations-panel";
import { SourceLaneView, type LaneForm } from "@/components/pipeline/source-lane";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { PageHeader } from "@/components/ui/page-header";
import { Skeleton } from "@/components/ui/skeleton";
import { JobStateChip } from "@/components/ui/status-chip";
import {
  PIPELINE_LIVE,
  destinationOffers,
  sourceLanes,
  sourceOffers,
  type PipelineLive,
} from "@/lib/domain/bindings";
import { describeCron } from "@/lib/domain/cron";
import { jobKindLabel } from "@/lib/domain/run-kinds";
import { useBindings, useLatestReceipts } from "@/lib/query/bindings";
import { useConnections } from "@/lib/query/connections";
import { effectiveRole, useJobs, useSession, type JobRow } from "@/lib/query/hooks";
import { useSchedules, useSources, type ScheduleRow } from "@/lib/query/steward";
import { useWebhooks } from "@/lib/query/webhooks";
import { useObservedChange } from "@/lib/use-motion";
import { useNow } from "@/lib/use-now";
import { useDatasetSlug } from "@/lib/use-dataset-slug";

function plural(n: number, noun: string): string {
  return `${String(n)} ${noun}${n === 1 ? "" : "s"}`;
}

/** The jobs that resolve a dataset: what "the run" in the middle is. */
const RESOLVING = new Set(["run_all_incremental", "run_all_full"]);

function ColumnTitle({ id, children }: { id: string; children: React.ReactNode }) {
  return (
    <CardHeader className="p-4 pb-2">
      <CardTitle
        id={id}
        role="heading"
        aria-level={2}
        className="text-muted-foreground text-xs font-medium tracking-wide uppercase"
      >
        {children}
      </CardTitle>
    </CardHeader>
  );
}

/** The arrow between two columns: down on a phone, across from `lg`. Decoration only. */
function Flow() {
  return (
    <span aria-hidden className="text-muted-foreground flex justify-center lg:pt-14">
      <ArrowDown className="size-4 lg:hidden" />
      <ArrowRight className="hidden size-4 lg:block" />
    </span>
  );
}

/**
 * The run, between what arrives and what leaves: each delivery that lands
 * starts an update run, and any run schedules this dataset has. The latest
 * resolving job's state marks in when a poll shows it changed while the
 * reader was here; a first render is still.
 */
function RunPanel({
  org,
  ds,
  jobs,
  schedules,
}: {
  org: string;
  ds: string;
  jobs: readonly JobRow[] | undefined;
  schedules: readonly ScheduleRow[] | undefined;
}) {
  const latest = jobs?.find((job) => RESOLVING.has(job.kind)) ?? null;
  const seen = useObservedChange(
    jobs === undefined ? undefined : latest ? `${latest.id}:${latest.state}` : null,
  );
  const scheduled = (schedules ?? []).filter(
    (schedule) => RESOLVING.has(schedule.kind) && schedule.enabled,
  );
  return (
    <CardContent className="flex flex-col gap-3 p-4 pt-0 text-sm">
      <p>
        Every delivery that lands starts an update run: new and changed records are matched and
        merged into golden records.
      </p>
      {scheduled.length > 0 && (
        <ul className="flex flex-col gap-1" data-testid="pipeline-run-schedules">
          {scheduled.map((schedule) => (
            <li key={schedule.id} className="text-xs" title={schedule.cron}>
              {jobKindLabel(schedule.kind)} {describeCron(schedule.cron) ?? schedule.cron}
            </li>
          ))}
        </ul>
      )}
      <div className="flex flex-col gap-1.5 border-t pt-3" data-testid="pipeline-run-latest">
        <span className="text-muted-foreground text-xs">Latest run</span>
        {jobs === undefined ? (
          <Skeleton className="h-5 w-32" />
        ) : latest === null ? (
          <span className="text-muted-foreground">No run yet</span>
        ) : (
          <span className="flex flex-wrap items-center gap-2">
            <span
              key={seen}
              className={seen > 0 ? "animate-mark-in" : undefined}
              data-watched={seen > 0 ? "true" : "false"}
            >
              <JobStateChip state={latest.state} />
            </span>
            <span title={latest.kind}>{jobKindLabel(latest.kind)}</span>
            <Link
              href={`/${org}/${ds}/runs/${latest.id}`}
              className="text-brand-ink underline-offset-4 hover:underline"
            >
              Open
            </Link>
          </span>
        )}
      </div>
      <p className="text-muted-foreground text-xs">
        <Link href={`/${org}/${ds}/runs`} className="text-brand-ink underline">
          Runs
        </Link>{" "}
        ·{" "}
        <Link href={`/${org}/${ds}/runs/schedules`} className="text-brand-ink underline">
          Schedules
        </Link>
      </p>
    </CardContent>
  );
}

/**
 * A dataset's pipeline (#1608): the sources that feed it, each on its own
 * cadence, the run that resolves what arrives, and the destinations its
 * results go to. Built from the dataset's bindings (#1605), which attach the
 * organisation's connections (#1604) to this dataset, in or out.
 *
 * Admins attach and remove each part inline; a steward may also deliver a
 * destination now or retry one that failed; everyone else reads the same
 * picture with no controls. One inline form is open at a time, so two
 * schedule builders never share the page.
 *
 * `live` is the seam for the parts not yet built server-side
 * (`PIPELINE_LIVE`); a test may pass its own.
 */
export function PipelineContent({
  org,
  live = PIPELINE_LIVE,
}: {
  org: string;
  live?: PipelineLive;
}) {
  const ds = useDatasetSlug();
  const session = useSession();
  const role = effectiveRole(session.data, org);
  const isAdmin = role === "admin";
  // Delivering now and retrying are a steward's, as on er-server.
  const canDeliver = role === "admin" || role === "steward";
  const now = useNow();
  const sources = useSources(org, ds);
  const bindings = useBindings(org, ds);
  const connections = useConnections(org);
  const webhooks = useWebhooks(org);
  const jobs = useJobs(org, ds);
  const schedules = useSchedules(org, ds);
  const [open, setOpen] = useState<string | null>(null);

  // The lanes wait for the connections too: a bound lane names its
  // connection, and drawing it before the list lands would flash "no longer
  // listed" at a connection that is. A list that fails to load names none.
  const connectionsKnown = connections.data !== undefined || connections.isError;
  const lanes = useMemo(
    () =>
      sources.data && bindings.data && connectionsKnown
        ? sourceLanes(sources.data.sources, bindings.data)
        : undefined,
    [sources.data, bindings.data, connectionsKnown],
  );
  const receipts = useLatestReceipts(org, ds, lanes?.map((lane) => lane.source) ?? []);
  const connectionRows = connections.data ?? [];
  const pullOffers = sourceOffers(connectionRows, live);
  const deliveryOffers = destinationOffers(connectionRows, live);

  const bound = lanes?.filter((lane) => lane.binding !== null).length;
  const outbound =
    bindings.data && webhooks.data
      ? bindings.data.filter((b) => b.direction === "egress").length +
        webhooks.data.filter((hook) => !hook.dataset || hook.dataset === ds).length
      : undefined;
  const failed = sources.isError || bindings.isError;

  return (
    <div
      className="mx-auto flex w-full max-w-6xl min-w-0 flex-col gap-4 lg:gap-6"
      data-testid="pipeline-page"
    >
      <PageHeader
        eyebrow={
          lanes && outbound !== undefined
            ? `${plural(lanes.length, "source")} · ${String(bound ?? 0)} pulled · ${plural(outbound, "destination")}`
            : undefined
        }
        title="Pipeline"
        description="Where this dataset's records come from and how often, the run that resolves them, and where its results go."
        actions={
          <Button asChild variant="outline">
            <Link href={`/${org}/settings/connections`}>
              <Cable /> Connections
            </Link>
          </Button>
        }
      />

      {failed ? (
        <p className="text-negative text-sm" role="alert">
          The pipeline could not be loaded — reload to try again.
        </p>
      ) : (
        <div className="grid gap-3 lg:grid-cols-[minmax(0,1fr)_1rem_minmax(0,16rem)_1rem_minmax(0,1fr)] lg:items-start">
          <Card data-testid="pipeline-sources">
            <ColumnTitle id="pipeline-sources-title">Sources in</ColumnTitle>
            {lanes === undefined ? (
              <Skeleton className="m-4 mt-0 h-28" />
            ) : lanes.length === 0 ? (
              <p className="text-muted-foreground p-4 pt-0 text-sm">
                No sources yet —{" "}
                <Link href={`/${org}/${ds}/sources/new`} className="text-brand-ink underline">
                  add one under Sources
                </Link>{" "}
                first, then choose where it is pulled from.
              </p>
            ) : (
              <ul className="divide-y border-t">
                {lanes.map((lane, index) => {
                  const binding = lane.binding;
                  const key = `source:${lane.source}`;
                  const form = open?.startsWith(`${key}:`)
                    ? (open.slice(key.length + 1) as LaneForm)
                    : null;
                  return (
                    <SourceLaneView
                      key={lane.source}
                      org={org}
                      ds={ds}
                      lane={lane}
                      connection={
                        binding
                          ? (connectionRows.find((c) => c.id === binding.connection_id) ?? null)
                          : null
                      }
                      receipt={receipts[index]?.data}
                      offers={pullOffers}
                      live={live}
                      isAdmin={isAdmin}
                      now={now}
                      open={form}
                      // Opening one form closes any other, so two schedule
                      // builders never share the page.
                      onOpen={(next) => {
                        setOpen(next === null ? null : `${key}:${next}`);
                      }}
                    />
                  );
                })}
              </ul>
            )}
          </Card>

          <Flow />

          <Card data-testid="pipeline-run">
            <ColumnTitle id="pipeline-run-title">The run</ColumnTitle>
            <RunPanel org={org} ds={ds} jobs={jobs.data} schedules={schedules.data} />
          </Card>

          <Flow />

          <Card data-testid="pipeline-destinations">
            <ColumnTitle id="pipeline-destinations-title">Destinations out</ColumnTitle>
            {bindings.data === undefined || webhooks.isPending || !connectionsKnown ? (
              <Skeleton className="m-4 mt-0 h-28" />
            ) : (
              <div className="border-t">
                <DestinationsPanel
                  org={org}
                  ds={ds}
                  bindings={bindings.data}
                  webhooks={webhooks.data}
                  connections={connectionRows}
                  offers={deliveryOffers}
                  live={live}
                  isAdmin={isAdmin}
                  canDeliver={canDeliver}
                  now={now}
                  open={
                    open?.startsWith("destination:")
                      ? (open.slice("destination:".length) as DestinationForm)
                      : null
                  }
                  onOpen={(next) => {
                    setOpen(next === null ? null : `destination:${next}`);
                  }}
                />
              </div>
            )}
          </Card>
        </div>
      )}
    </div>
  );
}
