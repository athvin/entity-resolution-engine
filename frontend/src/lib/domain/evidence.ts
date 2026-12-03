/**
 * The engine's evidence blob (review_queue.waterfall / match_scores.evidence)
 * is a FLAT dict straight from the model: `gamma_<column>` comparison levels,
 * `mw_<column>` log2 match weights, optional `mw_tf_adj_<column>` term-frequency
 * adjustments, and the total `match_weight`. This module folds it into
 * per-comparison rows the waterfall chart and the agreement grid can render.
 */

export interface EvidenceRow {
  column: string;
  /**
   * Comparison level the pair landed on (`dedupe-core/src/comparison.rs`):
   * `-1` when either side is blank, `0` for the lowest ("else") level, and
   * higher for closer agreement. How many levels a comparison has is not in
   * the blob, so a level above zero is "agree" and never guessed further.
   */
  gamma: number | null;
  /** log2 match weight, tf-adjustment folded in when present. */
  weight: number;
  /**
   * The part of `weight` that comes from how rare the value is
   * (`mw_tf_adj_<column>`): positive for an uncommon value, which says more,
   * negative for a common one, which says less. `null` when the comparison
   * has no term-frequency adjustment.
   */
  tfAdjustment: number | null;
  supports: boolean;
}

export interface Evidence {
  rows: EvidenceRow[];
  totalWeight: number | null;
}

const GAMMA_PREFIX = "gamma_";
const WEIGHT_PREFIX = "mw_";
const TF_PREFIX = "mw_tf_adj_";
const TOTAL_KEY = "match_weight";

export function parseEvidence(blob: Record<string, unknown> | null | undefined): Evidence {
  if (!blob) return { rows: [], totalWeight: null };
  const gammas = new Map<string, number>();
  const weights = new Map<string, number>();
  const adjustments = new Map<string, number>();
  let totalWeight: number | null = null;

  for (const [key, raw] of Object.entries(blob)) {
    const value = typeof raw === "number" ? raw : Number(raw);
    if (!Number.isFinite(value)) continue;
    if (key === TOTAL_KEY) {
      totalWeight = value;
    } else if (key.startsWith(TF_PREFIX)) {
      adjustments.set(key.slice(TF_PREFIX.length), value);
    } else if (key.startsWith(WEIGHT_PREFIX)) {
      weights.set(key.slice(WEIGHT_PREFIX.length), value);
    } else if (key.startsWith(GAMMA_PREFIX)) {
      gammas.set(key.slice(GAMMA_PREFIX.length), value);
    }
  }

  const columns = new Set([...gammas.keys(), ...weights.keys()]);
  const rows = [...columns]
    .map((column) => {
      const weight = (weights.get(column) ?? 0) + (adjustments.get(column) ?? 0);
      return {
        column,
        gamma: gammas.get(column) ?? null,
        weight,
        tfAdjustment: adjustments.get(column) ?? null,
        supports: weight >= 0,
      };
    })
    .sort((a, b) => Math.abs(b.weight) - Math.abs(a.weight));
  return { rows, totalWeight };
}

function signed(value: number): string {
  return `${value >= 0 ? "+" : ""}${value.toFixed(1)}`;
}

/**
 * "email: agree — supports the match (+4.1)" — the plain-language line per
 * comparison, with the rarity of the value said separately when it moved the
 * weight: "family name: agree — supports the match (+2.2, +0.4 of it because
 * the value is uncommon)".
 *
 * A blank side is neither agreement nor disagreement, and says so; it used to
 * read "disagree". A level above zero is "agree": with two levels that is an
 * exact match, which an earlier version called "partially agree".
 */
export function describeRow(row: EvidenceRow): string {
  const name = humanize(row.column);
  if (row.gamma === -1) {
    return `${name}: one side is blank — no evidence either way (${signed(row.weight)})`;
  }
  const direction = row.supports ? "supports the match" : "argues against";
  const agreement = row.gamma === null ? "" : row.gamma <= 0 ? "disagree — " : "agree — ";
  const tf =
    row.tfAdjustment !== null && Math.abs(row.tfAdjustment) >= 0.05
      ? `, ${signed(row.tfAdjustment)} of it because the value is ${row.tfAdjustment > 0 ? "uncommon" : "common"}`
      : "";
  return `${name}: ${agreement}${direction} (${signed(row.weight)}${tf})`;
}

export function humanize(column: string): string {
  return column.replaceAll("_", " ");
}
