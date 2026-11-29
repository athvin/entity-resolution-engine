import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { FirstResultsCard } from "@/components/dashboard/first-results";

const METRICS = {
  records: 1200,
  entities: 940,
  duplicate_groups: 210,
  records_in_duplicate_groups: 470,
  open_reviews: 18,
};

function card(watched: boolean, metrics = METRICS) {
  return render(<FirstResultsCard org="acme" ds="default" metrics={metrics} watched={watched} />);
}

describe("FirstResultsCard", () => {
  it("states every figure at full value, whether or not it was watched", () => {
    for (const watched of [true, false]) {
      const { unmount } = card(watched);
      expect(screen.getByTestId("first-results-records")).toHaveTextContent("Records in1,200");
      expect(screen.getByTestId("first-results-groups")).toHaveTextContent("Duplicate groups210");
      expect(screen.getByTestId("first-results-folded")).toHaveTextContent("Records folded260");
      expect(screen.getByTestId("first-results-golden")).toHaveTextContent("Golden records out940");
      expect(screen.getByTestId("first-results-close")).toHaveTextContent("Close calls waiting18");
      unmount();
    }
  });

  it("grows its bars only when the results were seen to arrive", () => {
    const { container, unmount } = card(true);
    expect(screen.getByTestId("first-results")).toHaveAttribute("data-watched", "true");
    expect(container.querySelectorAll(".motion-safe\\:animate-bar-grow")).toHaveLength(5);
    unmount();

    const still = card(false);
    expect(screen.getByTestId("first-results")).toHaveAttribute("data-watched", "false");
    expect(still.container.innerHTML).not.toMatch(/animate-/);
  });

  it("keeps the bars out of the accessibility tree: the figures say it all", () => {
    const { container } = card(true);
    const bars = container.querySelectorAll("[aria-hidden='true']");
    expect(bars).toHaveLength(5);
    for (const bar of bars) expect(bar).toHaveTextContent("");
  });

  it("offers the close calls when there are some, and the golden records always", () => {
    const { unmount } = card(false);
    expect(screen.getByTestId("first-results-review")).toHaveAttribute(
      "href",
      "/acme/default/reviews",
    );
    expect(screen.getByTestId("first-results-review")).toHaveTextContent(
      "Review the 18 close calls",
    );
    expect(screen.getByTestId("first-results-browse")).toHaveAttribute(
      "href",
      "/acme/default/records",
    );
    unmount();

    card(false, { ...METRICS, open_reviews: 0 });
    expect(screen.queryByTestId("first-results-review")).toBeNull();
    expect(screen.getByTestId("first-results-browse")).toBeInTheDocument();
  });
});
