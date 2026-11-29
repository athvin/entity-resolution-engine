import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { JobStateChip, StatusChip, type StatusTone } from "@/components/ui/status-chip";

/**
 * The chip's promise is that colour is the redundant channel. These pin the
 * two channels that are not: every tone draws a glyph, and no two tones share
 * one, so a chip with its colour removed still says which state it is.
 */
const TONES: StatusTone[] = ["positive", "caution", "negative", "brand", "neutral"];

function glyph(container: HTMLElement): string {
  return container.querySelector("svg")?.getAttribute("class") ?? "";
}

describe("StatusChip", () => {
  it("draws a different glyph for every tone, hidden from assistive tech", () => {
    const seen = new Set<string>();
    for (const tone of TONES) {
      const { container, unmount } = render(<StatusChip tone={tone}>state</StatusChip>);
      const svg = container.querySelector("svg");
      expect(svg).not.toBeNull();
      expect(svg).toHaveAttribute("aria-hidden", "true");
      seen.add(glyph(container));
      unmount();
    }
    expect(seen.size).toBe(TONES.length);
  });

  it("says the state in words", () => {
    render(<StatusChip tone="negative">failed</StatusChip>);
    expect(screen.getByText("failed")).toHaveAttribute("data-tone", "negative");
  });
});

describe("JobStateChip", () => {
  it.each([
    ["succeeded", "positive"],
    ["failed", "negative"],
    ["canceled", "neutral"],
    ["queued", "brand"],
    ["running", "brand"],
    ["retrying", "brand"],
    ["canceling", "brand"],
    ["something_new", "neutral"],
  ])("%s takes the %s tone and keeps its own word", (state, tone) => {
    render(<JobStateChip state={state} />);
    expect(screen.getByText(state)).toHaveAttribute("data-tone", tone);
  });

  it("tells a cancelled job from an unknown state by glyph", () => {
    const cancelled = render(<JobStateChip state="canceled" />);
    const a = glyph(cancelled.container);
    cancelled.unmount();
    const unknown = render(<JobStateChip state="something_new" />);
    expect(glyph(unknown.container)).not.toBe(a);
  });
});
