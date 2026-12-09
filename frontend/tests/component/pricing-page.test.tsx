import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, within } from "@testing-library/react";

import PricingPage from "@/app/(marketing)/pricing/page";
import { MarketingNav } from "@/components/marketing/marketing-nav";
import reference from "@/lib/pricing/reference.json";
import { pricingFixture } from "../pricing-estimate-fixture";

vi.mock("next/navigation", () => ({
  usePathname: () => "/pricing",
  useRouter: () => ({ prefetch: () => undefined }),
}));

const savingsExamples: Record<string, object> = {
  "750000/monthly/25": {
    ...reference.defaultSavings,
    netCents: 7_460_000,
    paybackTenths: 9,
    roiPct: 1381,
  },
  "750000/monthly/50": {
    ...reference.defaultSavings,
    duplicateCostCents: 20_000_000,
    hoursRecovered: 3328,
    netCents: 15_460_000,
    paybackTenths: 5,
    recoveredCents: 16_000_000,
    roiPct: 2863,
    timeLostCents: 50_000_000,
  },
  "4000000/yearly/25": {
    ...reference.defaultSavings,
    duplicateRecords: 400_000,
    netCents: null,
    paybackTenths: null,
    resolvedRecords: 320_000,
    roiPct: null,
  },
};

beforeEach(() => {
  vi.spyOn(globalThis, "fetch").mockImplementation((_url, options) => {
    if (typeof options?.body !== "string") throw new Error("expected pricing request JSON");
    const request: unknown = JSON.parse(options.body);
    const { quote, savings } = request as {
      quote?: { records: number; term: string };
      savings?: { users: number };
    };
    const key =
      quote && savings ? `${String(quote.records)}/${quote.term}/${String(savings.users)}` : "";
    return Promise.resolve(
      Response.json({ ...pricingFixture(request), savings: savingsExamples[key] ?? null }),
    );
  });
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe("the /pricing page", () => {
  it("renders the heading and the calculator, defaulting to Professional yearly", () => {
    render(<PricingPage />);
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent(
      "Pricing that follows your records.",
    );
    expect(screen.getByText(/online payments are not yet available/i)).toBeVisible();
    expect(screen.getByTestId("pricing-selected")).toHaveTextContent("Estimated first payment");
    expect(screen.getByTestId("pricing-tier")).toHaveTextContent("Professional");
    expect(screen.getByTestId("pricing-selected")).toHaveTextContent("$4,500");
  });

  it("says first that an account is free, with up to 200 records, and links to signup", () => {
    render(<PricingPage />);
    const line = screen.getByTestId("pricing-free-line");
    expect(within(line).getByRole("heading", { level: 2 })).toHaveTextContent(
      "Create an account free — your first 200 records are on us.",
    );
    expect(line).toHaveTextContent("needs no card");
    expect(screen.getByTestId("pricing-start-free")).toHaveAttribute(
      "href",
      "/login?intent=signup",
    );
    // Said before any price: the free line precedes the calculator in the page.
    const calculator = screen.getByTestId("pricing-calculator");
    expect(
      line.compareDocumentPosition(calculator) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
  });

  it("prices a count at or under 200 records as Free, and 201 as Standard", async () => {
    render(<PricingPage />);
    const input = screen.getByTestId("pricing-records");
    fireEvent.change(input, { target: { value: "150" } });
    expect(await screen.findByTestId("pricing-free")).toHaveTextContent(
      "Up to 200 records at no cost",
    );
    expect(within(screen.getByTestId("pricing-free")).getByRole("link")).toHaveAttribute(
      "href",
      "/login?intent=signup",
    );
    fireEvent.change(input, { target: { value: "201" } });
    expect(screen.queryByTestId("pricing-free")).toBeNull();
    expect(await screen.findByTestId("pricing-tier")).toHaveTextContent("Standard");
  });

  it("re-prices as the record count changes, and flags bad input inline", async () => {
    render(<PricingPage />);
    const input = screen.getByTestId("pricing-records");
    fireEvent.change(input, { target: { value: "250,000" } });
    expect(await screen.findByTestId("pricing-tier")).toHaveTextContent("Standard");

    fireEvent.change(input, { target: { value: "-3" } });
    expect(input).toHaveAttribute("aria-invalid", "true");
    expect(screen.getByTestId("pricing-records-error")).toHaveTextContent("negative");

    fireEvent.change(input, { target: { value: "30,000,000" } });
    expect(await screen.findByTestId("pricing-contact")).toHaveTextContent("Contact sales");
  });

  it("locks support as included on multi-year terms", () => {
    render(<PricingPage />);
    fireEvent.click(screen.getByRole("radio", { name: "3 years upfront" }));
    const support = screen.getByTestId("pricing-support");
    expect(support).toBeChecked();
    expect(support).toBeDisabled();
    expect(support.closest("label")).toHaveTextContent("Included");
  });

  it("shows 'Contact us' for custom rows in the reference grid", () => {
    render(<PricingPage />);
    const grid = screen.getByTestId("pricing-grid");
    const row = within(grid).getByRole("row", { name: /^5M records/ });
    expect(within(row).getAllByRole("link", { name: "Contact us" })).toHaveLength(4);
  });
});

describe("the savings calculator", () => {
  it("nets the value recovered against the price selected above", async () => {
    render(<PricingPage />);
    const savings = screen.getByTestId("savings-calculator");
    expect(within(savings).getByTestId("savings-recovered")).toHaveTextContent("$80,000");
    expect(within(savings).getByTestId("savings-net")).toHaveTextContent("$75,500");

    fireEvent.click(screen.getByRole("radio", { name: "Monthly" }));
    expect(await within(savings).findByTestId("savings-net")).toHaveTextContent("$74,600");

    fireEvent.change(within(savings).getByTestId("savings-users"), { target: { value: "50" } });
    expect(await within(savings).findByTestId("savings-recovered")).toHaveTextContent("$160,000");
  });

  it("flags a bad entry inline and drops the net when the price is a quote", async () => {
    render(<PricingPage />);
    const savings = screen.getByTestId("savings-calculator");
    const users = within(savings).getByTestId("savings-users");
    fireEvent.change(users, { target: { value: "0" } });
    expect(users).toHaveAttribute("aria-invalid", "true");
    expect(within(savings).getByTestId("savings-users-error")).toHaveTextContent("at least 1");
    fireEvent.change(users, { target: { value: "25" } });

    fireEvent.change(screen.getByTestId("pricing-records"), { target: { value: "4,000,000" } });
    expect(await within(savings).findByTestId("savings-net")).toHaveTextContent("—");
    expect(within(savings).getByTestId("savings-recovered")).toHaveTextContent("$80,000");
  });
});

describe("the main navigation", () => {
  it("has a Pricing item, marked current on /pricing", () => {
    render(<MarketingNav />);
    const pricing = screen.getByRole("link", { name: "Pricing" });
    expect(pricing).toHaveAttribute("href", "/pricing");
    expect(pricing).toHaveAttribute("aria-current", "page");
    // Docs now sits in the Resources dropdown, so it is matched by test id.
    expect(screen.getByTestId("marketing-nav-docs")).not.toHaveAttribute("aria-current");
  });
});
