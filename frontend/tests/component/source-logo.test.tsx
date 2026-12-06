import { render } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { SourceLogo } from "@/components/marketing/demo/source-logo";
import { SOURCE_NAMES } from "@/components/marketing/demo/story-model";

describe("source identifiers", () => {
  it("gives each source distinct, decorative initials alongside its full name", () => {
    const initials = SOURCE_NAMES.map((name) => {
      const { container, unmount } = render(<SourceLogo name={name} />);
      const svg = container.querySelector("svg");
      expect(svg).toHaveAttribute("aria-hidden", "true");
      expect(svg?.querySelector("path")).toBeNull();
      const text = svg?.textContent;
      expect(text).toMatch(/^[A-Z0-9]{2}$/);
      unmount();
      return text;
    });
    expect(new Set(initials).size).toBe(SOURCE_NAMES.length);
  });
});
