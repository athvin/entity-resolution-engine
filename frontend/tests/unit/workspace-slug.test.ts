import { describe, expect, it } from "vitest";

import { isUsableSlug, RESERVED_SLUGS, slugFor } from "@/lib/auth/workspace-slug";

describe("slugFor", () => {
  it.each([
    ["Acme", "acme"],
    ["Acme Corp.", "acme-corp"],
    ["  Müller & Söhne  ", "muller-sohne"],
    ["ÉCOLE 42", "ecole-42"],
    ["---", ""],
    ["日本", ""],
  ])("%s → %s", (name, slug) => {
    expect(slugFor(name)).toBe(slug);
  });

  it("stays within 48 characters and never ends on a hyphen", () => {
    const slug = slugFor(`${"a".repeat(47)} b`);
    expect(slug.length).toBeLessThanOrEqual(48);
    expect(slug.endsWith("-")).toBe(false);
  });
});

describe("isUsableSlug", () => {
  it("refuses every top-level route and marketing page", () => {
    for (const word of [
      "admin",
      "api",
      "app",
      "login",
      "welcome",
      "join",
      "docs",
      "pricing",
      "blog",
    ]) {
      expect(RESERVED_SLUGS.has(word)).toBe(true);
      expect(isUsableSlug(word)).toBe(false);
    }
  });

  it.each([
    ["acme", true],
    ["acme-2", true],
    ["a", false],
    ["-acme", false],
    ["acme--corp", false],
    ["Acme", false],
    ["acme_corp", false],
  ])("%s → %s", (slug, usable) => {
    expect(isUsableSlug(slug)).toBe(usable);
  });
});
