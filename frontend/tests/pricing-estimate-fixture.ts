import type { CalculateInput, Calculation } from "../src/lib/pricing/calculator";
import reference from "../src/lib/pricing/reference.json";

export function pricingFixture(input: unknown) {
  const { quote } = input as { quote?: CalculateInput };
  if (!quote) return { quote: null, savings: null };
  const { records, term: selected, support } = quote;
  const example = reference.exampleQuotes.find((example) => records <= example.records);
  const result = example
    ? ({ ...(support ? example.supported : example.base), records, selected } as Calculation)
    : { status: "contact-sales" as const, records, selected };
  return { quote: result, savings: null };
}
