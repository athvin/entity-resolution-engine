import { fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import PricingPage from "@/app/(marketing)/pricing/page";
import { MarketingNav } from "@/components/marketing/marketing-nav";

vi.mock("next/navigation", () => ({
  usePathname: () => "/pricing",
  useRouter: () => ({ prefetch: () => undefined }),
}));

/**
 * The /pricing route renders, and the main navigation leads to it.
 *
 * The figures themselves are pinned in tests/unit/pricing.test.ts against the
 * pure module; this file checks only that the page wires them up: one input
 * drives the result, validation shows inline, and the locked support state.
 */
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

  it("prices a count at or under 200 records as Free, and 201 as Standard", () => {
    render(<PricingPage />);
    const input = screen.getByTestId("pricing-records");
    fireEvent.change(input, { target: { value: "150" } });
    expect(screen.getByTestId("pricing-free")).toHaveTextContent("Up to 200 records at no cost");
    expect(within(screen.getByTestId("pricing-free")).getByRole("link")).toHaveAttribute(
      "href",
      "/login?intent=signup",
    );
    fireEvent.change(input, { target: { value: "201" } });
    expect(screen.queryByTestId("pricing-free")).toBeNull();
    expect(screen.getByTestId("pricing-tier")).toHaveTextContent("Standard");
  });

  it("re-prices as the record count changes, and flags bad input inline", () => {
    render(<PricingPage />);
    const input = screen.getByTestId("pricing-records");
    fireEvent.change(input, { target: { value: "250,000" } });
    expect(screen.getByTestId("pricing-tier")).toHaveTextContent("Standard");

    fireEvent.change(input, { target: { value: "-3" } });
    expect(input).toHaveAttribute("aria-invalid", "true");
    expect(screen.getByTestId("pricing-records-error")).toHaveTextContent("negative");

    fireEvent.change(input, { target: { value: "30,000,000" } });
    expect(screen.getByTestId("pricing-contact")).toHaveTextContent("Contact sales");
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
  it("nets the value recovered against the price selected above", () => {
    render(<PricingPage />);
    const savings = screen.getByTestId("savings-calculator");
    expect(within(savings).getByTestId("savings-recovered")).toHaveTextContent("$80,000");
    expect(within(savings).getByTestId("savings-net")).toHaveTextContent("$75,500");

    fireEvent.click(screen.getByRole("radio", { name: "Monthly" }));
    expect(within(savings).getByTestId("savings-net")).not.toHaveTextContent("$75,500");

    fireEvent.change(within(savings).getByTestId("savings-users"), { target: { value: "50" } });
    expect(within(savings).getByTestId("savings-recovered")).toHaveTextContent("$160,000");
  });

  it("flags a bad entry inline and drops the net when the price is a quote", () => {
    render(<PricingPage />);
    const savings = screen.getByTestId("savings-calculator");
    const users = within(savings).getByTestId("savings-users");
    fireEvent.change(users, { target: { value: "0" } });
    expect(users).toHaveAttribute("aria-invalid", "true");
    expect(within(savings).getByTestId("savings-users-error")).toHaveTextContent("at least 1");
    fireEvent.change(users, { target: { value: "25" } });

    fireEvent.change(screen.getByTestId("pricing-records"), { target: { value: "4,000,000" } });
    expect(within(savings).getByTestId("savings-net")).toHaveTextContent("—");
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
