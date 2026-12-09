import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { PriceCrescendo, pricingHref } from "@/components/marketing/demo/price-crescendo";
import { PricingCalculator } from "@/components/marketing/pricing/pricing-calculator";
import { formatRecords, formatUsd } from "@/lib/pricing/calculator";
import { PRICING_CONFIG } from "@/lib/pricing/config";
import { pricingFixture } from "../pricing-estimate-fixture";

/**
 * The home example and the calculator show the same quote for the same
 * record count. The link opens yearly pricing without the support add-on.
 */
describe("home's price", () => {
  beforeEach(() => {
    vi.spyOn(globalThis, "fetch").mockImplementation((_url, options) => {
      if (typeof options?.body !== "string") throw new Error("expected pricing request JSON");
      return Promise.resolve(Response.json(pricingFixture(JSON.parse(options.body))));
    });
  });
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    window.history.replaceState(null, "", "/");
  });

  it("is the pricing calculator's price for the same record count", async () => {
    for (const records of [10_000, 100_000, 300_000, 300_001, 999_999, 2_500_000]) {
      const { quote: result } = pricingFixture({
        quote: { records, term: "yearly", support: false },
      });
      if (result?.status !== "priced") throw new Error(`${String(records)} should have a price`);
      const yearly = formatUsd(result.options.yearly.perYearCents);

      render(<PriceCrescendo records={records} sources={3} />);
      await waitFor(() => {
        expect(screen.getByTestId("usage-estimate"), String(records)).toHaveTextContent(yearly);
      });
      expect(screen.getByTestId("usage-tier"), String(records)).toHaveTextContent(result.tier.name);
      cleanup();

      // /pricing, opened from the home page's link.
      window.history.replaceState(null, "", pricingHref(records));
      render(<PricingCalculator />);
      expect(screen.getByTestId("pricing-records"), String(records)).toHaveValue(
        formatRecords(records),
      );
      expect(await screen.findByTestId("pricing-tier"), String(records)).toHaveTextContent(
        result.tier.name,
      );
      expect(screen.getByTestId("pricing-selected"), String(records)).toHaveTextContent(yearly);
      cleanup();
    }
  });

  it("says 'Talk to us' above the largest tier", async () => {
    const top = PRICING_CONFIG.tiers.at(-1)?.maxRecords ?? 0;
    render(<PriceCrescendo records={top + 1} sources={2} />);
    await waitFor(() => {
      expect(screen.getByTestId("usage-estimate")).toHaveTextContent("Talk to us");
    });
    expect(screen.getByTestId("usage-estimate")).not.toHaveTextContent("$");
    expect(screen.getByTestId("usage-price")).toHaveAttribute("data-status", "contact-us");
  });

  it("sends only the record count when the source count changes", async () => {
    const { rerender } = render(<PriceCrescendo records={640_000} sources={1} />);
    await waitFor(() => {
      expect(screen.getByTestId("usage-estimate")).toHaveTextContent("$4,500");
    });
    rerender(<PriceCrescendo records={640_000} sources={8} />);
    expect(screen.getByTestId("usage-estimate")).toHaveTextContent("$4,500");
    expect(globalThis.fetch).toHaveBeenCalledOnce();
    expect(globalThis.fetch).toHaveBeenCalledWith(
      "/app-api/pricing/estimate",
      expect.objectContaining({
        body: '{"quote":{"records":640000,"term":"yearly","support":false}}',
      }),
    );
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
