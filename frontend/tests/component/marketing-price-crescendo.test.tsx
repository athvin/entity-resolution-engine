import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";

import { PriceCrescendo, pricingHref } from "@/components/marketing/demo/price-crescendo";
import { PricingCalculator } from "@/components/marketing/pricing/pricing-calculator";
import { calculate, formatRecords, formatUsd } from "@/lib/pricing/calculator";
import { PRICING_CONFIG } from "@/lib/pricing/config";

/**
 * Home 07 ends in a price, and it must be /pricing's price: both go through
 * `calculate` for the same record count (yearly, no support add-on, which is
 * where the calculator opens), and the link hands that count over.
 */
describe("home's price", () => {
  afterEach(() => {
    cleanup();
    window.history.replaceState(null, "", "/");
  });

  it("is the pricing calculator's price for the same record count", () => {
    for (const records of [10_000, 100_000, 300_000, 300_001, 999_999, 2_500_000]) {
      const result = calculate({ records, term: "yearly", support: false });
      if (result.status !== "priced") throw new Error(`${String(records)} is not priced`);
      const yearly = formatUsd(result.options.yearly.perYearCents);

      render(<PriceCrescendo records={records} sources={3} />);
      expect(screen.getByTestId("usage-estimate"), String(records)).toHaveTextContent(yearly);
      expect(screen.getByTestId("usage-tier"), String(records)).toHaveTextContent(result.tier.name);
      cleanup();

      // /pricing, opened from the home page's link.
      window.history.replaceState(null, "", pricingHref(records));
      render(<PricingCalculator />);
      expect(screen.getByTestId("pricing-records"), String(records)).toHaveValue(
        formatRecords(records),
      );
      expect(screen.getByTestId("pricing-tier"), String(records)).toHaveTextContent(
        result.tier.name,
      );
      expect(screen.getByTestId("pricing-selected"), String(records)).toHaveTextContent(yearly);
      cleanup();
    }
  });

  it("says 'Talk to us' above the largest tier", () => {
    const top = PRICING_CONFIG.tiers.at(-1)?.maxRecords ?? 0;
    render(<PriceCrescendo records={top + 1} sources={2} />);
    expect(screen.getByTestId("usage-estimate")).toHaveTextContent("Talk to us");
    expect(screen.getByTestId("usage-estimate")).not.toHaveTextContent("$");
    expect(screen.getByTestId("usage-price")).toHaveAttribute("data-status", "contact-us");
  });

  it("never prices a source: only the record count moves it", () => {
    const estimates = [1, 4, 8].map((sources) => {
      render(<PriceCrescendo records={640_000} sources={sources} />);
      const text = screen.getByTestId("usage-estimate").textContent;
      cleanup();
      return text;
    });
    expect(new Set(estimates).size).toBe(1);
  });

  it("hands the count to /pricing's calculator", () => {
    render(<PriceCrescendo records={640_000} sources={3} />);
    expect(screen.getByRole("link", { name: /See full pricing/ })).toHaveAttribute(
      "href",
      "/pricing?records=640000#calculator",
    );
  });

  it("ignores a records parameter that is not a count", () => {
    window.history.replaceState(null, "", "/pricing?records=lots#calculator");
    render(<PricingCalculator />);
    expect(screen.getByTestId("pricing-records")).toHaveValue(
      formatRecords(PRICING_CONFIG.DEFAULT_RECORDS),
    );
  });
});
