"use client";

import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { FeaturePanel } from "@/components/ui/feature-panel";
import { PageHeader } from "@/components/ui/page-header";
import { Skeleton } from "@/components/ui/skeleton";
import { Sparkline } from "@/components/insights/sparkline";
import {
  useInsights,
  useSourceAttribution,
  type InsightRow,
  type SourceAttribution,
} from "@/lib/query/insights";

import { useDatasetSlug } from "@/lib/use-dataset-slug";
/** A count with grouped digits. */
function count(value: number): string {
  return value.toLocaleString();
}

/** A rate as a percentage to one decimal, or an em dash for "no answer". */
function percent(value: number | null): string {
  return value === null ? "—" : `${(value * 100).toFixed(1)}%`;
}

/** A ratio to two decimals, or an em dash. */
function ratio(value: number | null): string {
  return value === null ? "—" : value.toFixed(2);
}

/** `YYYY-MM-DD HH:MM` from the server's instant, sliced rather than localised. */
function stamp(value: string): string {
  return value.replace("T", " ").slice(0, 16);
}

/**
 * The change between the newest snapshot and the one before it, as a signed
 * string — or null when there is no previous one to compare against.
 *
 * Signed explicitly, because the sign IS the information: a duplicate rate that
 * moved +0.4 points and one that moved −0.4 are opposite news, and this product
 * has no hue to carry that.
 */
function delta(
  series: InsightRow[],
  pick: (row: InsightRow) => number | null,
  // A rate is DISPLAYED as a percentage, so its change must be too. Reporting
  // the raw fraction renders a jump from 36.4% to 46.2% as "+0.1", which reads
  // as a tenth of a point — the opposite of what happened. The unit a number is
  // shown in and the unit its change is shown in have to be the same one.
  unit: { scale: number; suffix: string } = { scale: 1, suffix: "" },
): string | null {
  const [newest, previous] = series;
  if (!newest || !previous) return null;
  const a = pick(newest);
  const b = pick(previous);
  if (a === null || b === null) return null;
  const diff = (a - b) * unit.scale;
  if (diff === 0) return `no change${unit.suffix}`;
  return `${diff > 0 ? "+" : "−"}${Math.abs(diff).toLocaleString(undefined, {
    maximumFractionDigits: 1,
  })}${unit.suffix} since the previous run`;
}

interface Tile {
  id: string;
  title: string;
  description: string;
  /** The newest value, already formatted. */
  value: (row: InsightRow) => string;
  /** The series for the sparkline, newest-first like the source. */
  points: (series: InsightRow[]) => (number | null)[];
  /** The signed change against the previous snapshot. */
  change: (series: InsightRow[]) => string | null;
}

const TILES: Tile[] = [
  {
    id: "duplicate-rate",
    title: "Duplicate rate",
    // O7a counts duplicate RECORDS as well as groups, and this is the records
    // one: counting only groups calls a five-record cluster and a two-record
    // cluster the same amount of duplication, which is how a worsening corpus
    // looks flat.
    description:
      "Share of records that have at least one duplicate, counted by record, not by group.",
    value: (row) => percent(row.duplicate_rate),
    points: (series) => series.map((r) => r.duplicate_rate),
    change: (series) => delta(series, (r) => r.duplicate_rate, { scale: 100, suffix: " points" }),
  },
  {
    id: "duplicate-groups",
    title: "Duplicate groups",
    description: "Groups holding more than one record.",
    value: (row) => count(row.duplicate_groups),
    points: (series) => series.map((r) => r.duplicate_groups),
    change: (series) => delta(series, (r) => r.duplicate_groups),
  },
  {
    id: "largest-group",
    title: "Largest group",
    // O7a kept this deliberately: a sudden jump here is the signature of an
    // over-merge, and an average cluster size hides it completely.
    description: "Records in the biggest group. A sudden jump can be a sign of an over-merge.",
    value: (row) => count(row.largest_group),
    points: (series) => series.map((r) => r.largest_group),
    change: (series) => delta(series, (r) => r.largest_group),
  },
  {
    id: "review-backlog",
    title: "Review backlog",
    description: "Pairs still waiting for a person to decide.",
    value: (row) => count(row.review_backlog),
    points: (series) => series.map((r) => r.review_backlog),
    change: (series) => delta(series, (r) => r.review_backlog),
  },
];

/** The first tile leads the page in the panel; the rest follow as rows. */
const LEAD = TILES[0];

/**
 * Resolution metrics over time (O7a's surface, built in O7b-1).
 *
 * Every dashboard number has always been computed LIVE from the lake, so the
 * product could say what is true now and nothing about the direction of travel
 * — and "is the duplicate rate going up" is the question an operator actually
 * has. O7a started retaining the snapshots to answer it and `GET /insights`
 * had no caller at all; this is the caller.
 */
export function InsightsContent({ org }: { org: string }) {
  const ds = useDatasetSlug();
  const insights = useInsights(org, ds);
  const series = insights.data ?? [];
  const newest = series[0];

  return (
    <div
      className="mx-auto flex w-full max-w-6xl min-w-0 flex-col gap-4 lg:gap-6"
      data-testid="insights-page"
    >
      <PageHeader title="Insights" description="How your duplicates are changing, run by run." />

      {LEAD && (
        <FeaturePanel
          title={LEAD.title}
          description={LEAD.description}
          data-testid={`insight-${LEAD.id}`}
          figure={
            newest && (
              <p className="text-6xl leading-none font-light tracking-tight tabular-nums">
                {LEAD.value(newest)}
              </p>
            )
          }
          finding={newest && (LEAD.change(series) ?? "one run so far, no trend yet")}
        >
          {insights.isPending ? (
            <Skeleton className="h-44 w-full" />
          ) : newest === undefined ? (
            <p className="text-muted-foreground text-sm">
              No runs yet. The first one starts the series.
            </p>
          ) : (
            <div className="flex flex-col gap-2">
              <Sparkline
                points={LEAD.points(series)}
                label={`${LEAD.title} over the last ${String(series.length)} run(s)`}
                testId={`insight-${LEAD.id}-spark`}
                className="h-44 gap-2"
              />
              <div className="text-muted-foreground flex justify-between text-xs" aria-hidden>
                <span>Oldest run</span>
                <span>Newest run</span>
              </div>
            </div>
          )}
        </FeaturePanel>
      )}

      <Card className="divide-y">
        {TILES.slice(1).map((tile) => (
          <div
            key={tile.id}
            className="grid gap-x-8 gap-y-3 p-4 lg:grid-cols-[minmax(0,1fr)_22rem] lg:items-center lg:px-6"
            data-testid={`insight-${tile.id}`}
          >
            <div className="flex flex-col gap-1">
              <h2 className="text-sm font-semibold">{tile.title}</h2>
              <p className="text-muted-foreground max-w-prose text-sm">{tile.description}</p>
            </div>
            <div className="grid grid-cols-[7rem_minmax(0,1fr)] items-end gap-x-4 gap-y-1">
              {insights.isPending ? (
                <Skeleton className="col-span-2 h-16 w-full" />
              ) : newest === undefined ? (
                <p className="text-muted-foreground col-span-2 text-sm">
                  No runs yet — the first one starts the series.
                </p>
              ) : (
                <>
                  <p className="text-3xl font-light tracking-tight tabular-nums">
                    {tile.value(newest)}
                  </p>
                  <Sparkline
                    points={tile.points(series)}
                    label={`${tile.title} over the last ${String(series.length)} run(s)`}
                    testId={`insight-${tile.id}-spark`}
                  />
                  <p className="text-muted-foreground col-span-2 text-xs">
                    {tile.change(series) ?? "one run so far — no trend yet"}
                  </p>
                </>
              )}
            </div>
          </div>
        ))}
      </Card>

      <SourceAttributionCard org={org} />

      <Card data-testid="insights-series">
        <CardHeader className="p-4 pb-1 lg:p-6 lg:pb-2">
          <CardTitle className="text-sm font-semibold">Every snapshot</CardTitle>
          <CardDescription>One row per run, newest first.</CardDescription>
        </CardHeader>
        <CardContent className="overflow-x-auto p-0">
          {insights.isPending ? (
            <Skeleton className="m-4 h-32" />
          ) : series.length === 0 ? (
            <p className="text-muted-foreground p-4 text-sm">
              No snapshots yet — one is written at the end of every run.
            </p>
          ) : (
            <table className="w-full min-w-[46rem] text-sm">
              <thead>
                <tr className="text-muted-foreground border-b text-left text-xs">
                  <th className="px-4 py-1.5 font-medium lg:pl-6">Captured</th>
                  <th className="py-1.5 pr-4 font-medium">Records</th>
                  <th className="py-1.5 pr-4 font-medium">Entities</th>
                  <th className="py-1.5 pr-4 font-medium">Dup. rate</th>
                  <th className="py-1.5 pr-4 font-medium">Groups</th>
                  <th className="py-1.5 pr-4 font-medium">Largest</th>
                  <th className="py-1.5 pr-4 font-medium">Records/entity</th>
                  <th className="py-1.5 pr-4 font-medium">Backlog</th>
                </tr>
              </thead>
              <tbody>
                {series.map((row) => (
                  <tr key={row.run_id} className="border-b last:border-0" data-testid="insight-row">
                    <td className="px-4 py-2 font-mono text-xs lg:pl-6">
                      {stamp(row.captured_at)}
                    </td>
                    <td className="py-2 pr-4 tabular-nums">{count(row.records)}</td>
                    <td className="py-2 pr-4 tabular-nums">{count(row.entities)}</td>
                    <td className="py-2 pr-4 tabular-nums">{percent(row.duplicate_rate)}</td>
                    <td className="py-2 pr-4 tabular-nums">{count(row.duplicate_groups)}</td>
                    <td className="py-2 pr-4 tabular-nums">{count(row.largest_group)}</td>
                    <td className="py-2 pr-4 tabular-nums">{ratio(row.records_per_entity)}</td>
                    <td className="py-2 pr-4 tabular-nums">{count(row.review_backlog)}</td>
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

/**
 * Which feed the duplicates come from.
 *
 * Bars from zero rather than a pie: these quantities are COMPARED, not
 * apportioned, and the design standard rules pies out for exactly that reason.
 * Each source's bar is its share of the worst source's duplicate count, so the
 * question "is one feed dominating this" is answerable at a glance.
 *
 * `contributed_groups` sits beside the count rather than inside the bar because
 * it is a different fact: a source can account for few duplicate RECORDS while
 * touching many groups, which is the signature of a feed that adds one bad row
 * to everything rather than one bad batch.
 */
function SourceAttributionCard({ org }: { org: string }) {
  const ds = useDatasetSlug();
  const attribution = useSourceAttribution(org, ds);
  const sources: SourceAttribution[] = attribution.data?.sources ?? [];
  const worst = Math.max(...sources.map((s) => s.duplicate_records), 1);

  return (
    <Card data-testid="insight-sources">
      <CardHeader className="p-4 pb-1 lg:p-6 lg:pb-2">
        <CardTitle className="text-sm font-semibold">Where the duplicates come from</CardTitle>
        <CardDescription>
          Which source to fix first, from the newest run. A source can hold few duplicate records
          and still appear in many groups.
        </CardDescription>
      </CardHeader>
      <CardContent className="p-4 pt-2 lg:p-6 lg:pt-2">
        {attribution.isPending ? (
          <Skeleton className="h-24 w-full" />
        ) : sources.length === 0 ? (
          <p className="text-muted-foreground text-sm">
            No attribution yet — one is written at the end of every run.
          </p>
        ) : (
          <ul className="flex flex-col gap-2.5">
            {sources.map((source) => (
              <li key={source.source_system} data-testid={`insight-source-${source.source_system}`}>
                <div className="flex items-baseline justify-between gap-3 text-sm">
                  <span className="font-medium">{source.source_system}</span>
                  <span className="text-muted-foreground tabular-nums">
                    {count(source.duplicate_records)} of {count(source.records)} records ·{" "}
                    {percent(source.duplicate_rate)} · {count(source.contributed_groups)} group
                    {source.contributed_groups === 1 ? "" : "s"}
                  </span>
                </div>
                <div className="bg-muted mt-1 h-1.5 w-full rounded-sm">
                  <div
                    className="bg-foreground/60 h-1.5 w-(--bar-w) rounded-sm"
                    style={
                      {
                        "--bar-w": `${String(Math.max((source.duplicate_records / worst) * 100, 1))}%`,
                      } as React.CSSProperties
                    }
                    data-testid={`insight-source-bar-${source.source_system}`}
                  />
                </div>
              </li>
            ))}
          </ul>
        )}
      </CardContent>
    </Card>
  );
}
