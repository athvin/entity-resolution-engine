import { render } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import {
  SOURCE_BADGES,
  SourceGlyph,
  SourceLogo,
  sourceBrand,
} from "@/components/marketing/demo/source-logo";
import { SOURCE_NAMES } from "@/components/marketing/demo/story-model";

describe("source logos", () => {
  it("gives the four branded sources a mark and a colour token", () => {
    const branded = SOURCE_NAMES.filter((n) => sourceBrand(n) !== undefined);
    expect(branded).toEqual([
      "Google Sheets",
      "Salesforce",
      "S3 files",
      "Shopify",
      "HubSpot",
      "ZoomInfo",
    ]);
    for (const name of branded) {
      const { container, unmount } = render(<SourceLogo name={name} />);
      const svg = container.querySelector("svg");
      expect(svg, name).toHaveAttribute("aria-hidden", "true");
      expect(svg?.querySelector("path")?.getAttribute("d")?.length, name).toBeGreaterThan(100);
      unmount();
    }
  });

  it("draws ZoomInfo's knocked-out Z over its square", () => {
    const { container } = render(<SourceLogo name="ZoomInfo" />);
    expect(container.querySelector("svg")).toHaveAttribute("viewBox", "0 0 64 64");
    expect(container.querySelectorAll("path")).toHaveLength(2);
    expect(container.querySelector(".source-logo-knockout")).not.toBeNull();
  });

  it("keeps protocols on a generic, decorative icon", () => {
    for (const name of ["SFTP", "Custom API"] as const) {
      expect(sourceBrand(name)).toBeUndefined();
      const { container, unmount } = render(<SourceLogo name={name} />);
      expect(container.querySelector("svg")).toHaveAttribute("aria-hidden", "true");
      unmount();
    }
  });

  // A record mark carries its source (#1623): the logo where there is one, in
  // the mark's own ink, and two letters for a protocol. Never a brand colour.
  it("gives every source a glyph a record mark can carry", () => {
    for (const name of SOURCE_NAMES) {
      const { container, unmount } = render(
        <svg>
          <SourceGlyph name={name} size={10} />
        </svg>,
      );
      const glyph = container.querySelector(`[data-glyph="${name}"]`);
      expect(glyph, name).not.toBeNull();
      if (sourceBrand(name)) {
        expect(glyph?.querySelector("path"), name).toHaveAttribute("fill", "currentColor");
      } else {
        expect(glyph?.textContent, name).toMatch(/^[A-Z]{2}$/);
      }
      expect(container.innerHTML, name).not.toMatch(/--brand-|#[0-9a-f]{6}/i);
      unmount();
    }
    expect(SOURCE_BADGES).toEqual({ SFTP: "SF", "Custom API": "CA" });
  });
});
