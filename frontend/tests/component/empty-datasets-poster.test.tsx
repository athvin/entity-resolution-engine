import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { EmptyDatasetsPoster } from "@/components/datasets/empty-poster";

describe("EmptyDatasetsPoster", () => {
  it("draws three source records becoming one golden record, hidden from assistive tech", () => {
    const { container } = render(<EmptyDatasetsPoster />);
    const poster = screen.getByTestId("datasets-empty-poster");
    // Decorative: the sentence beside it says what to do.
    expect(poster).toHaveAttribute("aria-hidden", "true");
    expect(poster.querySelectorAll("li")).toHaveLength(3);
    expect(poster).toHaveTextContent("Golden record");
    expect(poster).toHaveTextContent("Meridian Supply");
    // A still picture: nothing on it animates, on load or ever.
    expect(container.querySelector('[class*="animate-"]')).toBeNull();
  });
});
