import { describe, expect, it } from "vitest";

import { cn } from "@/lib/utils";

/**
 * `cn` decides which classes survive a merge, so a tailwind-merge release that
 * changes a conflict rule moves the UI without touching a component. 3.7.3 did
 * exactly that: a later `text-2xl` started dropping `CardTitle`'s
 * `leading-none`, and every titled card in the visual baselines grew 8px.
 * These cases pin the Tailwind CSS v4 behaviour the baselines were rendered
 * with, so the next such change fails here rather than as a pixel diff.
 */
describe("cn", () => {
  it("keeps an earlier leading-* when a theme font size follows", () => {
    expect(cn("leading-none font-semibold tracking-tight", "text-2xl")).toBe(
      "leading-none font-semibold tracking-tight text-2xl",
    );
  });

  it("keeps an earlier leading-* when an arbitrary font size follows", () => {
    expect(cn("leading-tight", "text-[13px]")).toBe("leading-tight text-[13px]");
  });

  it("lets a font size with a line-height modifier override leading-*", () => {
    expect(cn("leading-none", "text-lg/7")).toBe("text-lg/7");
  });

  it("still resolves ordinary conflicts to the later class", () => {
    expect(cn("flex flex-col space-y-1.5 p-6", "space-y-2 text-center")).toBe(
      "flex flex-col p-6 space-y-2 text-center",
    );
    expect(cn("text-sm", "text-base")).toBe("text-base");
  });
});
