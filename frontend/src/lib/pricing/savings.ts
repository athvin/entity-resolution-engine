export interface SavingsInput {
  users: number;
  costPerUserCents: number;
  timeLostBp: number;
  duplicateShareBp: number;
  duplicateRateBp: number;
  resolvedBp: number;
}

export interface SavingsResult {
  /** Annual cost of the time lost to bad data. */
  timeLostCents: number;
  /** The part of it caused by duplicates. */
  duplicateCostCents: number;
  /** The part of that DupeZero recovers: the headline figure. */
  recoveredCents: number;
  hoursRecovered: number;
  duplicateRecords: number | null;
  resolvedRecords: number | null;
  /** Null when there is no price to compare against. */
  netCents: number | null;
  /** Net benefit as a whole percent of the cost. */
  roiPct: number | null;
  /** Months of recovered value that pay for a year, to one decimal; null if never. */
  paybackMonths: number | null;
}

export type WholeError = "empty" | "not-a-number" | "too-small" | "too-large";

/**
 * Parses a whole number a visitor typed: commas, spaces and a leading `$` are
 * allowed; decimals are rounded down to the whole unit the field asks for.
 */
export function parseWhole(
  text: string,
  { min, max }: { min: number; max: number },
): { ok: true; value: number } | { ok: false; error: WholeError } {
  const cleaned = text.replace(/[\s,$]/g, "");
  if (cleaned === "") return { ok: false, error: "empty" };
  if (!/^-?\d+(\.\d+)?$/.test(cleaned)) return { ok: false, error: "not-a-number" };
  const value = Math.floor(Number(cleaned));
  if (value < min) return { ok: false, error: "too-small" };
  if (value > max) return { ok: false, error: "too-large" };
  return { ok: true, value };
}

export function wholeErrorMessage(error: WholeError, min: string, max: string): string {
  switch (error) {
    case "empty":
      return "Enter a number.";
    case "not-a-number":
      return "Use digits only, for example 25.";
    case "too-small":
      return `Enter at least ${min}.`;
    case "too-large":
      return `Enter at most ${max}.`;
  }
}

/** Hours, as "1,664". */
export function formatHours(hours: number): string {
  return new Intl.NumberFormat("en-US").format(hours);
}
