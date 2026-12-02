import { render, screen, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { NavRail } from "@/components/shell/nav-rail";
import { NAV_GROUPS, NAV_ITEMS } from "@/lib/nav";

/**
 * The rail's two data-derived branches: which group an item sits under, and
 * whether the Reviews row carries a count.
 *
 * The count is the part worth pinning. It has three states that all render a
 * plausible rail: a number, nothing because none are waiting, and nothing
 * because the answer is not known yet. A zero drawn while the query is still
 * loading would tell a steward the queue is empty when it is not.
 */

let openReviews: number | undefined;

vi.mock("next/navigation", () => ({
  usePathname: () => "/acme/default/reviews",
  useParams: () => ({ ds: "default" }),
}));

vi.mock("@/lib/query/hooks", () => ({
  useMetrics: () => ({
    data: openReviews === undefined ? undefined : { open_reviews: openReviews },
  }),
}));

beforeEach(() => {
  openReviews = undefined;
});

describe("NavRail", () => {
  it("puts every item under exactly one labelled group, in group order", () => {
    render(<NavRail org="acme" />);
    const labels: string[] = [];
    for (const group of NAV_GROUPS) {
      const section = screen.getByRole("group", { name: group.label });
      for (const link of within(section).getAllByRole("link")) {
        labels.push(link.textContent);
      }
    }
    expect(labels).toEqual(NAV_ITEMS.map((item) => item.label));
    expect(new Set(NAV_ITEMS.map((item) => item.group))).toEqual(
      new Set(NAV_GROUPS.map((group) => group.id)),
    );
  });

  it("marks the current screen", () => {
    render(<NavRail org="acme" />);
    expect(screen.getByRole("link", { name: "Reviews" })).toHaveAttribute("aria-current", "page");
    expect(screen.getByRole("link", { name: "Dashboard" })).not.toHaveAttribute("aria-current");
  });

  it("shows how many reviews are waiting", () => {
    openReviews = 14;
    render(<NavRail org="acme" />);
    expect(screen.getByTestId("nav-review-count")).toHaveTextContent("14 waiting");
  });

  it("draws no count when none are waiting", () => {
    openReviews = 0;
    render(<NavRail org="acme" />);
    expect(screen.queryByTestId("nav-review-count")).toBeNull();
  });

  it("draws no count, and no zero, before the answer is known", () => {
    render(<NavRail org="acme" />);
    expect(screen.queryByTestId("nav-review-count")).toBeNull();
  });
});
