import type { Metrics, RunRow } from "@/lib/query/hooks";

/**
 * A dataset's first results (#1350): what its first resolution turned the
 * delivered records into, in the order it happened. Each figure carries the
 * share of the records that went in, for the card's decorative bar; the
 * figure itself is the number, and the bar never stands in for it.
 */
export interface FirstResultsFigure {
  key: "records" | "groups" | "folded" | "golden" | "close";
  label: string;
  value: number;
  /** The bar's length: this figure over the records that went in, 0..1. */
  share: number;
}

export function firstResultsFigures(metrics: Metrics): FirstResultsFigure[] {
  const records = metrics.records;
  const share = (value: number) => (records > 0 ? Math.min(1, Math.max(0, value / records)) : 0);
  // Folded: the records that joined another record's golden record, which is
  // every record in, less one per golden record out.
  const folded = Math.max(0, records - metrics.entities);
  return [
    { key: "records", label: "Records in", value: records, share: share(records) },
    {
      key: "groups",
      label: "Duplicate groups",
      value: metrics.duplicate_groups,
      share: share(metrics.duplicate_groups),
    },
    { key: "folded", label: "Records folded", value: folded, share: share(folded) },
    {
      key: "golden",
      label: "Golden records out",
      value: metrics.entities,
      share: share(metrics.entities),
    },
    {
      key: "close",
      label: "Close calls waiting",
      value: metrics.open_reviews,
      share: share(metrics.open_reviews),
    },
  ];
}

/**
 * Whether the dashboard is showing a dataset's first results: it has records,
 * and its run ledger holds exactly one succeeded run.
 *
 * `resolvedSeen` covers the moment between a resolving job seen to succeed and
 * the ledger's own refresh. The metrics and the runs are read again together,
 * but they land separately; without it, the metrics arriving first would hide
 * the checklist a beat before the ledger let the card show, and the dashboard
 * would blink between the two.
 */
export function isFirstResults(
  records: number,
  runs: readonly RunRow[],
  resolvedSeen: boolean,
): boolean {
  if (records <= 0) return false;
  const succeeded = runs.filter((run) => run.status === "succeeded").length;
  return succeeded === 1 || (succeeded === 0 && resolvedSeen);
}
