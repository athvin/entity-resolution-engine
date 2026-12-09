"use client";

import { useEffect, useState } from "react";

import {
  TERMS,
  type CalculateInput,
  type Calculation,
  type GridMetric,
  type GridRow,
} from "./calculator";
import type { SavingsInput, SavingsResult } from "./savings";
import reference from "./reference.json";

export type SavingsAssumptions = SavingsInput;

interface EstimateInput {
  quote?: CalculateInput | undefined;
  savings?: SavingsAssumptions | undefined;
}

type SavingsEstimate = Omit<SavingsResult, "paybackMonths"> & { paybackTenths: number | null };

interface Estimate {
  quote: Calculation | null;
  savings: SavingsEstimate | null;
}

const path: string | null = "/app-api/pricing/estimate";
const settleMs = 120;
const initialQuote = { records: reference.defaultRecords, term: "yearly", support: false };
const defaultQuote = reference.defaultQuote as Calculation;
const homeQuote = reference.homeQuote as Calculation;

type RequestState =
  | { request: string; quoteKey: string; result: Estimate; error: false }
  | { request: string; result: null; error: true };

function matchesDefaultQuote(quote: CalculateInput | undefined) {
  return (
    quote?.records === initialQuote.records &&
    quote.term === initialQuote.term &&
    quote.support === initialQuote.support
  );
}

function matchesDefaults({ quote, savings }: EstimateInput) {
  if (!matchesDefaultQuote(quote)) return false;
  if (!savings) return true;
  const keys = Object.keys(reference.savingsInputs) as (keyof SavingsAssumptions)[];
  return keys.every((key) => savings[key] === reference.savingsInputs[key]);
}

async function requestEstimate(
  endpoint: string,
  body: string,
  signal: AbortSignal,
): Promise<Estimate> {
  const response = await fetch(endpoint, {
    method: "POST",
    headers: { "content-type": "application/json" },
    credentials: "omit",
    body,
    signal,
  });
  if (!response.ok) throw new Error("The estimate failed");
  return (await response.json()) as Estimate;
}

export function usePricingEstimate(input: EstimateInput) {
  const fixedQuote = matchesDefaultQuote(input.quote)
    ? defaultQuote
    : input.quote?.records === homeQuote.records &&
        input.quote.term === "yearly" &&
        !input.quote.support
      ? homeQuote
      : null;
  const staticEstimate = input.savings
    ? matchesDefaults(input)
      ? { quote: defaultQuote, savings: reference.defaultSavings }
      : null
    : fixedQuote
      ? { quote: fixedQuote, savings: null }
      : null;
  const request =
    !path || staticEstimate || (!input.quote && !input.savings) ? null : JSON.stringify(input);
  const quoteKey = input.quote ? JSON.stringify(input.quote) : "";
  const [state, setState] = useState<RequestState | null>(null);

  useEffect(() => {
    if (request === null || path === null) return;
    const controller = new AbortController();
    const timer = setTimeout(() => {
      void requestEstimate(path, request, controller.signal)
        .then((result) => {
          if (!controller.signal.aborted) setState({ request, quoteKey, result, error: false });
        })
        .catch(() => {
          if (!controller.signal.aborted) setState({ request, result: null, error: true });
        });
    }, settleMs);
    return () => {
      clearTimeout(timer);
      controller.abort();
    };
  }, [quoteKey, request]);

  const completed = request !== null && state?.request === request ? state : null;
  return {
    estimate: staticEstimate ?? completed?.result ?? null,
    quote: fixedQuote ?? (state?.result && state.quoteKey === quoteKey ? state.result.quote : null),
    loading: request !== null && completed === null,
    error: completed?.error ?? false,
    preview: path === null,
  };
}

const metricField = {
  dueAtSignup: "dueAtSignupCents",
  perYear: "perYearCents",
  perMonth: "perMonthCents",
} as const;

export function publishedGrid(support: boolean, metric: GridMetric): GridRow[] {
  return reference.exampleQuotes.map(({ label, records, base, supported }) => {
    const price = (support ? supported : base) as Calculation;
    const cells = Object.fromEntries(
      TERMS.map((term) => [
        term,
        price.status === "priced"
          ? price.options[term][metricField[metric]]
          : price.status === "free"
            ? 0
            : null,
      ]),
    ) as GridRow["cells"];
    return { label, records, cells };
  });
}
