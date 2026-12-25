"use client";

import type { CSSProperties } from "react";

import { FeaturePanel } from "@/components/ui/feature-panel";
import { Skeleton } from "@/components/ui/skeleton";
import { sizeBands, type ClusterSize } from "@/lib/domain/distributions";
import { useDistributions } from "@/lib/query/distributions";
import { useDatasetSlug } from "@/lib/use-dataset-slug";

function count(value: number): string {
  return value.toLocaleString("en-US");
}

/**
 * How big the groups are (#1523): every entity holding more than one record,
 * by size, from a grouped count over the whole membership, not a page of it.
 *
 * Most groups are pairs; the tail is where an over-broad blocking rule or a
 * low auto-merge threshold shows, because one bad link joins two groups and
 * the size jumps. So the strip keeps the tail visible however small it is.
 * Bars are hand-rolled DOM, scaled from zero by group count, with the number
 * beside each.
 */
export function ClusterSizeBody({ sizes }: { sizes: readonly ClusterSize[] }) {
  const { singletons, bands, largest } = sizeBands(sizes);
  const groups = bands.reduce((sum, band) => sum + band.entities, 0);
  if (groups === 0 && singletons === 0) {
    return (
      <p className="text-muted-foreground text-sm" data-testid="cluster-sizes-empty">
        No entities yet. The sizes fill in after the first run.
      </p>
    );
  }
  const most = Math.max(...bands.map((band) => band.entities), 1);
  return (
    <div className="flex flex-col gap-4">
      <ol className="grid grid-cols-5 items-start gap-2 sm:gap-4" data-testid="cluster-sizes">
        {bands.map((band) => (
          <li
            key={band.label}
            className="flex min-w-0 flex-col gap-1.5"
            data-testid={`cluster-size-${band.label}`}
          >
            <span
              className="bg-foreground/10 relative block h-28 overflow-hidden rounded-xl"
              aria-hidden="true"
            >
              <span
                className="from-brand to-brand-ink absolute inset-x-0 bottom-0 h-(--bar-h) rounded-xl bg-linear-to-t"
                style={
                  {
                    // A floor so a real-but-small tail is still visible as one.
                    "--bar-h": `${String(band.entities === 0 ? 0 : Math.max(4, (band.entities / most) * 100))}%`,
                  } as CSSProperties
                }
              />
            </span>
            <span className="text-xs font-medium">{band.label} records</span>
            <span className="text-muted-foreground text-xs tabular-nums">
              {count(band.entities)} {band.entities === 1 ? "group" : "groups"}
              <span className="hidden sm:inline"> · {count(band.records)} records</span>
            </span>
          </li>
        ))}
      </ol>
      <p className="text-muted-foreground text-sm" data-testid="cluster-sizes-summary">
        {groups === 0
          ? `No group yet: all ${count(singletons)} records stand alone.`
          : `${count(groups)} ${groups === 1 ? "group holds" : "groups hold"} more than one record, the largest ${count(largest ?? 0)}. ${count(singletons)} ${singletons === 1 ? "record matched" : "records matched"} nothing and ${singletons === 1 ? "stands" : "stand"} alone.`}
      </p>
    </div>
  );
}

export function ClusterSizeStrip({ org }: { org: string }) {
  const ds = useDatasetSlug();
  const distributions = useDistributions(org, ds);
  const groups = distributions.data
    ? sizeBands(distributions.data.cluster_sizes).bands.reduce(
        (sum, band) => sum + band.entities,
        0,
      )
    : undefined;
  return (
    <FeaturePanel
      title="How big the groups are"
      description="Most should be pairs. Very large groups can mean a matching rule is too loose."
      figure={
        groups !== undefined && (
          <p className="text-6xl leading-none font-light tracking-tight tabular-nums lg:text-7xl">
            {count(groups)}
          </p>
        )
      }
      finding={groups !== undefined && (groups === 1 ? "duplicate group" : "duplicate groups")}
      data-testid="cluster-size-strip"
    >
      {distributions.isPending ? (
        <Skeleton className="h-40 w-full" />
      ) : distributions.isError ? (
        <p className="text-negative text-sm" role="alert" data-testid="cluster-sizes-error">
          The group sizes could not be read.
        </p>
      ) : (
        <ClusterSizeBody sizes={distributions.data.cluster_sizes} />
      )}
    </FeaturePanel>
  );
}
