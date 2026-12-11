"use client";

import { useRef, useState } from "react";
import Link from "next/link";
import { useQuery } from "@tanstack/react-query";
import { Database, Loader2, Upload } from "lucide-react";

import { AutoIngestPanel } from "@/components/sources/auto-ingest-panel";
import { SourceAnalysisPanel } from "@/components/sources/source-analysis";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Skeleton } from "@/components/ui/skeleton";
import { PageHeader } from "@/components/ui/page-header";
import { bffFetch, BffRequestError } from "@/lib/api/client";
import { ACTIVE_JOB_STATES, effectiveRole, useSession } from "@/lib/query/hooks";
import type { components } from "@/lib/api/schema";
import { workspaceApiPrefix } from "@/lib/api/workspace-prefix";
import { queryKeys } from "@/lib/query/keys";
import { useSources } from "@/lib/query/sources";
import { useImportFile } from "@/lib/query/steward";
import { cn } from "@/lib/utils";
import { useDatasetSlug } from "@/lib/use-dataset-slug";
import { relativeTime } from "@/lib/format";
import { useNow } from "@/lib/use-now";
import { ROLE_RANK } from "@/lib/domain/roles";

export interface ReceiptRow {
  id: string;
  run_id: string;
  source_system: string;
  new_count: number;
  changed_count: number;
  unchanged_count: number;
  tombstone_count: number;
  resurrected_count: number;
  /**
   * Screening (E9b): how the delivery's records landed against the corpus.
   * NULL for a delivery that was never screened — a run that scored nothing —
   * which is why these are nullable rather than defaulted to 0. "Screened and
   * nothing matched" is a different fact from "not screened", and the panel
   * says so rather than drawing a zero either way.
   */
  matched_count: number | null;
  review_count: number | null;
  unmatched_count: number | null;
  screened_at: string | null;
  created_at: string;
}

function ReceiptsPanel({ org }: { org: string }) {
  const ds = useDatasetSlug();
  const now = useNow();
  const receipts = useQuery({
    queryKey: [...queryKeys.org(org), "receipts"],
    queryFn: () =>
      bffFetch(`${workspaceApiPrefix}/orgs/${org}/datasets/${ds}/imports/receipts?limit=20`),
    refetchInterval: 30_000,
  });
  return (
    <Card data-testid="receipts">
      <CardHeader className="p-4 pb-1 lg:p-6 lg:pb-2">
        <CardTitle className="text-muted-foreground text-xs font-medium tracking-wide uppercase">
          Delivery receipts — did my file do anything?
        </CardTitle>
        <CardDescription>
          The last three columns are the screening: of the records a delivery landed, how many the
          engine already knew, how many it wants a decision on, and how many are new. An em dash
          means the delivery was never screened — a run that scored nothing, which is not the same
          as nothing matching.
        </CardDescription>
      </CardHeader>
      <CardContent className="overflow-x-auto p-4 pt-2 lg:p-6 lg:pt-2">
        {receipts.isPending ? (
          <Skeleton className="h-20 w-full" />
        ) : (receipts.data?.items.length ?? 0) === 0 ? (
          <p className="text-muted-foreground text-sm">No deliveries recorded yet.</p>
        ) : (
          <table className="w-full min-w-[36rem] text-sm">
            <thead>
              <tr className="text-muted-foreground border-b text-left text-xs uppercase">
                <th className="py-1.5 pr-4 font-medium">Source</th>
                <th className="py-1.5 pr-4 font-medium">New</th>
                <th className="py-1.5 pr-4 font-medium">Changed</th>
                <th className="py-1.5 pr-4 font-medium">Unchanged</th>
                <th className="py-1.5 pr-4 font-medium">Removed</th>
                <th className="py-1.5 pr-4 font-medium">Already known</th>
                <th className="py-1.5 pr-4 font-medium">To review</th>
                <th className="py-1.5 pr-4 font-medium">New to you</th>
                <th className="py-1.5 font-medium">Delivered</th>
              </tr>
            </thead>
            <tbody>
              {receipts.data?.items.map((receipt) => {
                const noop =
                  receipt.new_count === 0 &&
                  receipt.changed_count === 0 &&
                  receipt.tombstone_count === 0;
                return (
                  <tr key={receipt.id} className="border-b last:border-0">
                    <td className="py-2 pr-4 font-medium">{receipt.source_system}</td>
                    <td className="py-2 pr-4 tabular-nums">{receipt.new_count}</td>
                    <td className="py-2 pr-4 tabular-nums">{receipt.changed_count}</td>
                    <td className="text-muted-foreground py-2 pr-4 tabular-nums">
                      {receipt.unchanged_count}
                      {noop && " — identical delivery, not a failure"}
                    </td>
                    <td className="py-2 pr-4 tabular-nums">{receipt.tombstone_count}</td>
                    {/*
                      An em dash where the delivery was never screened, rather
                      than a 0: "screened and nothing matched" and "not
                      screened" are different facts, and a zero would assert
                      the first while meaning the second.
                    */}
                    <td className="text-muted-foreground py-2 pr-4 tabular-nums">
                      {receipt.matched_count ?? "—"}
                    </td>
                    <td className="py-2 pr-4 font-medium tabular-nums">
                      {receipt.review_count ?? "—"}
                    </td>
                    <td className="py-2 pr-4 tabular-nums">{receipt.unmatched_count ?? "—"}</td>
                    <td className="text-muted-foreground py-2 text-xs">
                      <time dateTime={receipt.created_at} title={receipt.created_at}>
                        {relativeTime(receipt.created_at, now)}
                      </time>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        )}
      </CardContent>
    </Card>
  );
}

function ActivationStatus({ org, ds, id }: { org: string; ds: string; id: string }) {
  const [open, setOpen] = useState(false);
  const activation = useQuery({
    queryKey: [...queryKeys.sources(org, ds), "activation", id],
    queryFn: () =>
      bffFetch(`${workspaceApiPrefix}/orgs/${org}/datasets/${ds}/sources/activations/${id}`),
    enabled: open,
    refetchInterval: (query) =>
      open && query.state.data && ACTIVE_JOB_STATES.has(query.state.data.sample_state)
        ? 3_000
        : false,
  });
  const receipt = activation.data;
  return (
    <details
      onToggle={(event) => {
        setOpen(event.currentTarget.open);
      }}
    >
      <summary className="cursor-pointer py-2 text-sm font-medium">Activation status</summary>
      {open &&
        (activation.isError ? (
          <p role="alert">{activation.error.message}</p>
        ) : !receipt ? (
          <Skeleton className="h-12 w-full" />
        ) : (
          <div className="space-y-2 py-2 text-sm">
            <p>Activated with config v{receipt.config_version}</p>
            <ul className="space-y-1">
              {[
                ["Training", receipt.train_job_id, receipt.train_state],
                ["Rebuild", receipt.rebuild_job_id, receipt.rebuild_state],
                ["Sample run", receipt.sample_job_id, receipt.sample_state],
              ].map(
                ([label, job, status]) =>
                  job && (
                    <li key={job}>
                      <Link className="text-brand-ink underline" href={`/${org}/${ds}/runs/${job}`}>
                        {label}
                      </Link>
                      {" · "}
                      {status}
                    </li>
                  ),
              )}
            </ul>
          </div>
        ))}
    </details>
  );
}

function SourceCard({
  org,
  name,
  isSteward,
  activationId,
}: {
  org: string;
  name: string;
  isSteward: boolean;
  activationId?: string | null | undefined;
}) {
  const ds = useDatasetSlug();
  const importFile = useImportFile(org, ds);
  const inputRef = useRef<HTMLInputElement>(null);
  const [dragging, setDragging] = useState(false);
  const [message, setMessage] = useState<string | null>(null);
  // Whether the last delivery was refused. A refusal is said by its own words
  // (the server's reason, or "upload failed") and the negative colour repeats it.
  const [refused, setRefused] = useState(false);

  function deliver(file: File) {
    setMessage(null);
    setRefused(false);
    importFile.mutate(
      { source: name, file },
      {
        onSuccess: (result) => {
          setMessage(`queued — job ${result.job.id.slice(-8)} runs the import`);
        },
        onError: (error) => {
          setRefused(true);
          setMessage(error instanceof BffRequestError ? error.message : "upload failed");
        },
      },
    );
  }

  return (
    <Card
      data-testid={`source-${name}`}
      className={cn(dragging && "border-brand")}
      onDragOver={(event) => {
        if (!isSteward) return;
        event.preventDefault();
        setDragging(true);
      }}
      onDragLeave={() => {
        setDragging(false);
      }}
      onDrop={(event) => {
        if (!isSteward) return;
        event.preventDefault();
        setDragging(false);
        const file = event.dataTransfer.files.item(0);
        if (file) deliver(file);
      }}
    >
      <CardHeader className="p-4 pb-1 lg:p-6 lg:pb-2">
        <CardTitle className="flex items-center gap-2 text-base">
          <span className="bg-brand-subtle text-brand-ink flex size-8 items-center justify-center rounded-lg">
            <Database className="size-4" />
          </span>
          {name}
        </CardTitle>
      </CardHeader>
      <CardContent className="flex flex-col gap-3 p-4 pt-2 lg:p-6 lg:pt-2">
        <p className="text-muted-foreground text-sm">
          {isSteward
            ? "Drop a CSV here or choose a file — the import runs as an incremental job."
            : "Read-only: importing needs the steward role."}
        </p>
        {activationId && <ActivationStatus org={org} ds={ds} id={activationId} />}
        {isSteward && (
          <div className="flex items-center gap-3">
            <input
              ref={inputRef}
              type="file"
              accept=".csv,text/csv"
              className="hidden"
              data-testid={`source-${name}-file`}
              onChange={(event) => {
                const file = event.target.files?.item(0);
                if (file) deliver(file);
                event.target.value = "";
              }}
            />
            <Button
              variant="outline"
              size="sm"
              disabled={importFile.isPending}
              onClick={() => inputRef.current?.click()}
              data-testid={`source-${name}-upload`}
            >
              {importFile.isPending ? <Loader2 className="animate-spin" /> : <Upload />}
              Import file
            </Button>
            {message && (
              <span
                className={cn("text-xs", refused ? "text-negative" : "text-muted-foreground")}
                data-testid={`source-${name}-status`}
              >
                {message}
              </span>
            )}
          </div>
        )}
        {/* #1614: what the latest delivery says the key, change time and
            mapping should be, and whether its rows fit the dataset's grain. */}
        {isSteward && <SourceAnalysisPanel org={org} ds={ds} source={name} />}
      </CardContent>
    </Card>
  );
}

export function SourcesContent({ org }: { org: string }) {
  const ds = useDatasetSlug();
  const sources = useSources(org, ds);
  const session = useSession();
  const role = effectiveRole(session.data, org);
  const isSteward = role !== null && ROLE_RANK[role] >= ROLE_RANK.steward;

  return (
    <div
      className="mx-auto flex w-full max-w-4xl min-w-0 flex-col gap-4 lg:gap-6"
      data-testid="sources-page"
    >
      <PageHeader
        title="Sources"
        description="Where your records come from. Each source keeps its own copy."
        actions={
          <span className="flex items-center gap-3">
            {sources.data && (
              <span className="text-muted-foreground text-xs">
                config v{sources.data.config_version}
              </span>
            )}
            {role === "admin" && (
              <Button size="sm" asChild data-testid="new-source">
                <Link href={`/${org}/${ds}/sources/new`}>New source</Link>
              </Button>
            )}
          </span>
        }
      />

      {sources.isPending ? (
        <Skeleton className="h-48 w-full" />
      ) : (sources.data?.sources.length ?? 0) === 0 ? (
        <Card>
          <CardContent className="text-muted-foreground p-8 text-center text-sm">
            {role === "admin"
              ? "No sources yet — add one to start importing records."
              : "No sources yet — an admin adds the first one."}
          </CardContent>
        </Card>
      ) : (
        <div className="grid gap-4 lg:grid-cols-2">
          {sources.data?.sources.map((source) => (
            <SourceCard
              key={source.name}
              org={org}
              name={source.name}
              isSteward={isSteward}
              activationId={source.last_activation_id}
            />
          ))}
        </div>
      )}

      {/* Auto-ingest sits ABOVE receipts: it answers "where do I put the
          file", which comes before "did the file do anything". */}
      <AutoIngestPanel org={org} sources={sources.data?.sources.map((s) => s.name) ?? []} />

      <ReceiptsPanel org={org} />

      <Card>
        <CardContent className="text-muted-foreground flex flex-wrap items-center gap-2 p-4 text-xs">
          Every import runs as a job.
          <Link
            href={`/${org}/${ds}/runs`}
            className="text-brand-ink font-medium underline-offset-4 hover:underline"
          >
            Watch imports land in Runs
          </Link>
        </CardContent>
      </Card>
    </div>
  );
}

declare module "@/lib/api/contract" {
  interface BffResponseOverrides {
    r_051eba764d265b71: [
      `/api/orgs/${string}/datasets/${string}/sources/activations/${string}`,
      components["schemas"]["SourceActivationReceipt"],
    ];
  }
}
