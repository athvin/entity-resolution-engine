/**
 * The shape of the resolved corpus (#1523), as er-server's `read::Distributions`
 * serves it, and the arithmetic the config studio and the duplicates page do
 * over it. Pure, so every count a screen states is unit-tested here.
 */
import type { Thresholds } from "@/lib/domain/config";

/** Stored pairs scoring in `[lower, upper)`; the last bucket closes at 1.0. */
export interface ScoreBucket {
  lower: number;
  upper: number;
  pairs: number;
}

/** How many entities hold `size` records. */
export interface ClusterSize {
  size: number;
  entities: number;
}

export interface Distributions {
  snapshot: number;
  /** A hundred 0.01-wide buckets, lowest first, empty ones included. */
  scores: ScoreBucket[];
  /** One row per size that occurs, smallest first. */
  cluster_sizes: ClusterSize[];
}

/**
 * Half a hundredth: a bucket edge and a threshold are both hundredths, but
 * arrive as floats, so they are compared with room for the last bit.
 */
const EDGE = 0.005;

/** Every pair the lake holds a score for: those at or above review when scored. */
export function storedPairs(scores: readonly ScoreBucket[]): number {
  return scores.reduce((sum, bucket) => sum + bucket.pairs, 0);
}

/** Pairs scoring at or above `threshold` (a hundredth, as every threshold is). */
export function pairsAtLeast(scores: readonly ScoreBucket[], threshold: number): number {
  return scores
    .filter((bucket) => bucket.lower >= threshold - EDGE)
    .reduce((sum, bucket) => sum + bucket.pairs, 0);
}

/**
 * Each band's pairs under `thresholds`, from the full histogram. Exact for any
 * threshold the studio can set, because a threshold moves in hundredths and a
 * bucket is a hundredth wide: no bucket straddles one.
 */
export function histogramBands(
  scores: readonly ScoreBucket[],
  thresholds: Thresholds,
): { apart: number; decide: number; join: number } {
  const join = pairsAtLeast(scores, thresholds.auto_merge);
  const decide = pairsAtLeast(scores, thresholds.review_low) - join;
  return { apart: storedPairs(scores) - join - decide, decide, join };
}

/**
 * Sums `scores` into `count` equal buckets over `[from, 1]`, for a chart that
 * draws coarser bars than the data holds. Pairs below `from` are left out.
 */
export function rebucket(scores: readonly ScoreBucket[], from: number, count: number): number[] {
  const out = new Array<number>(count).fill(0);
  const width = (1 - from) / count;
  for (const bucket of scores) {
    if (bucket.pairs === 0 || bucket.lower < from - EDGE) continue;
    const index = Math.min(count - 1, Math.floor((bucket.lower - from + EDGE) / width));
    out[index] = (out[index] ?? 0) + bucket.pairs;
  }
  return out;
}

/** One band of the cluster-size strip. */
export interface SizeBand {
  /** `"2"`, `"5–9"`, `"10+"`. */
  label: string;
  entities: number;
  records: number;
}

/** The strip's bands, above the singletons: 2, 3, 4, 5–9 and 10+. */
const SIZE_BANDS: readonly { label: string; min: number; max: number }[] = [
  { label: "2", min: 2, max: 2 },
  { label: "3", min: 3, max: 3 },
  { label: "4", min: 4, max: 4 },
  { label: "5–9", min: 5, max: 9 },
  { label: "10+", min: 10, max: Number.POSITIVE_INFINITY },
];

/**
 * The groups by size, and the records left on their own. Every band is
 * returned, empty or not, so the strip keeps its shape between datasets.
 */
export function sizeBands(sizes: readonly ClusterSize[]): {
  singletons: number;
  bands: SizeBand[];
  largest: number | null;
} {
  const bands = SIZE_BANDS.map(({ label, min, max }) => {
    const inBand = sizes.filter((row) => row.size >= min && row.size <= max);
    return {
      label,
      entities: inBand.reduce((sum, row) => sum + row.entities, 0),
      records: inBand.reduce((sum, row) => sum + row.size * row.entities, 0),
    };
  });
  const singletons = sizes
    .filter((row) => row.size === 1)
    .reduce((sum, row) => sum + row.entities, 0);
  const groups = sizes.filter((row) => row.size > 1 && row.entities > 0);
  const largest = groups.length > 0 ? Math.max(...groups.map((row) => row.size)) : null;
  return { singletons, bands, largest };
}
