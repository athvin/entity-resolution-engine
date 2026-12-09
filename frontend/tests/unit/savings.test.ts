import { describe, expect, it } from "vitest";

import { formatHours, parseWhole, wholeErrorMessage } from "@/lib/pricing/savings";

describe("parseWhole", () => {
  const bounds = { min: 1, max: 5_000 };
  it("accepts commas, spaces and a dollar sign, and floors decimals", () => {
    expect(parseWhole(" $1,250 ", bounds)).toEqual({ ok: true, value: 1_250 });
    expect(parseWhole("12.9", bounds)).toEqual({ ok: true, value: 12 });
  });
  it("names each failure", () => {
    expect(parseWhole("", bounds)).toEqual({ ok: false, error: "empty" });
    expect(parseWhole("ten", bounds)).toEqual({ ok: false, error: "not-a-number" });
    expect(parseWhole("0", bounds)).toEqual({ ok: false, error: "too-small" });
    expect(parseWhole("-4", bounds)).toEqual({ ok: false, error: "too-small" });
    expect(parseWhole("5,001", bounds)).toEqual({ ok: false, error: "too-large" });
  });
  it("has a message for every failure", () => {
    expect(wholeErrorMessage("empty", "1", "5,000")).toBe("Enter a number.");
    expect(wholeErrorMessage("not-a-number", "1", "5,000")).toMatch(/digits/);
    expect(wholeErrorMessage("too-small", "1", "5,000")).toBe("Enter at least 1.");
    expect(wholeErrorMessage("too-large", "1", "5,000")).toBe("Enter at most 5,000.");
  });
});

describe("formatHours", () => {
  it("groups thousands", () => {
    expect(formatHours(10_400_000)).toBe("10,400,000");
  });
});
