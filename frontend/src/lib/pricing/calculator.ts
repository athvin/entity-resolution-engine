import { PRICING_CONFIG, type PricingConfig, type TierId } from "./config";

export const TERMS = ["monthly", "yearly", "twoYear", "threeYear"] as const;
export type Term = (typeof TERMS)[number];

export const TERM_LABELS: Record<Term, string> = {
  monthly: "Monthly",
  yearly: "Yearly upfront",
  twoYear: "2 years upfront",
  threeYear: "3 years upfront",
};

export interface OptionResult {
  term: Term;
  /** Billed per month (Monthly) or once upfront (every other term). */
  billing: "monthly" | "upfront";
  /** The term in months: 12 for Monthly, which is shown over a year. */
  months: number;
  dueAtSignupCents: number;
  /** Recurring cost per year, excluding onboarding. */
  perYearCents: number;
  perMonthCents: number;
  /** Monthly: twelve months plus onboarding. Upfront terms: the upfront price. */
  totalCents: number;
  onboardingCents: number;
  /** Charged once on Monthly; free on every upfront term (1, 2 or 3 years). */
  onboarding: "charged" | "free";
  support: "added" | "not-added" | "included";
  /** Saving in cost per year against Monthly with the same support setting. */
  savingsPct: number;
}

export type TierKind = TierId | "custom";

export type Calculation =
  | {
      status: "priced";
      records: number;
      tier: { id: TierKind; name: string; capRecords: number | null };
      /** True when the price is a custom-band estimate rather than a list price. */
      estimate: boolean;
      annualListCents: number;
      selected: Term;
      options: Record<Term, OptionResult>;
      /** The term with the lowest cost per year. */
      cheapest: Term;
      competitor: CompetitorComparison | null;
    }
  | {
      /** At or under the free plan's records (#1632): no price, no card. */
      status: "free";
      records: number;
      /** The free plan's cap, `FREE_PLAN_RECORDS`. */
      capRecords: number;
      selected: Term;
    }
  | {
      /** Above the largest tier with custom estimates switched off. */
      status: "contact-us";
      records: number;
      selected: Term;
    }
  | {
      /** Above the largest record count any estimate covers. */
      status: "contact-sales";
      records: number;
      selected: Term;
    };

export interface CompetitorComparison {
  competitorCents: number;
  /** Our annual list price against theirs: negative means we are cheaper. */
  differencePct: number;
}

export interface CalculateInput {
  records: number;
  term: Term;
  support: boolean;
}

export type GridMetric = "dueAtSignup" | "perYear" | "perMonth";

export const GRID_METRIC_LABELS: Record<GridMetric, string> = {
  dueAtSignup: "Estimated first payment",
  perYear: "Cost per year",
  perMonth: "Cost per month",
};

export interface GridRow {
  label: string;
  records: number;
  /** Cents per term, or null where the row asks to contact us. */
  cells: Record<Term, number | null>;
}

/** "$4,500", "$517.50": cents shown only when present (see SHOW_CENTS_WHEN_FRACTIONAL). */
export function formatUsd(cents: number, config: PricingConfig = PRICING_CONFIG): string {
  const fractional = cents % 100 !== 0;
  if (fractional && config.SHOW_CENTS_WHEN_FRACTIONAL) {
    return new Intl.NumberFormat("en-US", {
      style: "currency",
      currency: config.currency,
      minimumFractionDigits: 2,
      maximumFractionDigits: 2,
    }).format(cents / 100);
  }
  const dollars = Math.floor((cents + 50) / 100);
  return new Intl.NumberFormat("en-US", {
    style: "currency",
    currency: config.currency,
    maximumFractionDigits: 0,
  }).format(dollars);
}

export function formatRecords(records: number): string {
  return new Intl.NumberFormat("en-US").format(records);
}

/** "5M", "2.5M", "300K". */
export function formatCompactRecords(records: number): string {
  if (records >= 1_000_000) return `${String(records / 1_000_000)}M`;
  return `${String(records / 1_000)}K`;
}

export type RecordsError = "empty" | "not-a-number" | "not-an-integer" | "zero" | "negative";

export const RECORDS_ERROR_MESSAGES: Record<RecordsError, string> = {
  empty: "Enter a record count.",
  "not-a-number": "Enter a number, like 750,000.",
  "not-an-integer": "Enter a whole number of records.",
  zero: "Enter at least 1 record.",
  negative: "Record counts can’t be negative.",
};

/** Parse what someone typed: thousands separators and spaces are allowed. */
export function parseRecords(
  input: string,
): { ok: true; records: number } | { ok: false; error: RecordsError } {
  const cleaned = input.replace(/[,\s_]/g, "");
  if (cleaned === "") return { ok: false, error: "empty" };
  if (!/^[+-]?\d*\.?\d+$/.test(cleaned)) return { ok: false, error: "not-a-number" };
  const value = Number(cleaned);
  if (value < 0) return { ok: false, error: "negative" };
  if (!Number.isInteger(value) || !Number.isSafeInteger(value)) {
    return { ok: false, error: "not-an-integer" };
  }
  if (value === 0) return { ok: false, error: "zero" };
  return { ok: true, records: value };
}

/** Slider position (0..SLIDER_STEPS) to a record count, on a log scale, to 3 significant figures. */
export function sliderToRecords(position: number, config: PricingConfig = PRICING_CONFIG): number {
  const lo = Math.log10(config.SLIDER_MIN_RECORDS);
  const hi = Math.log10(config.SLIDER_MAX_RECORDS);
  const t = Math.min(1, Math.max(0, position / config.SLIDER_STEPS));
  const raw = 10 ** (lo + t * (hi - lo));
  const magnitude = 10 ** (Math.floor(Math.log10(raw)) - 2);
  const rounded = Math.round(raw / magnitude) * magnitude;
  return Math.min(config.SLIDER_MAX_RECORDS, Math.max(config.SLIDER_MIN_RECORDS, rounded));
}

/** A record count to the nearest slider position, clamped to the slider's range. */
export function recordsToSlider(records: number, config: PricingConfig = PRICING_CONFIG): number {
  const lo = Math.log10(config.SLIDER_MIN_RECORDS);
  const hi = Math.log10(config.SLIDER_MAX_RECORDS);
  const clamped = Math.min(config.SLIDER_MAX_RECORDS, Math.max(config.SLIDER_MIN_RECORDS, records));
  return Math.round(((Math.log10(clamped) - lo) / (hi - lo)) * config.SLIDER_STEPS);
}
