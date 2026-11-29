import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { ProvisionMark } from "@/components/shell/provision-mark";

describe("ProvisionMark", () => {
  it("shows the house dots while provisioning, and no check", () => {
    const { container } = render(<ProvisionMark state="provisioning" watched={false} />);
    expect(screen.queryByTestId("provision-finished")).toBeNull();
    expect(container.querySelector("[aria-hidden='true']")).not.toBeNull();
  });

  it("marks the check in when the flip to active was watched", () => {
    render(<ProvisionMark state="active" watched />);
    const mark = screen.getByTestId("provision-finished");
    expect(mark).toHaveAttribute("data-watched", "true");
    expect(mark.getAttribute("class")).toContain("motion-safe:animate-mark-in");
  });

  it("shows the check still when the flip was not watched", () => {
    render(<ProvisionMark state="active" watched={false} />);
    const mark = screen.getByTestId("provision-finished");
    expect(mark).toHaveAttribute("data-watched", "false");
    expect(mark.getAttribute("class")).not.toContain("animate-");
  });

  it("says nothing for any other state", () => {
    const { container } = render(<ProvisionMark state="suspended" watched={false} />);
    expect(container).toBeEmptyDOMElement();
  });
});
