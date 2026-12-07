import { describe, expect, it } from "vitest";

import {
  offerCopy,
  parsePatch,
  resumesAt,
  shouldOffer,
  TOUR_VERSIONS,
  type OnboardingState,
} from "@/lib/domain/onboarding";

const fresh = (overrides: Partial<OnboardingState> = {}): OnboardingState => ({
  kind: "member",
  version: TOUR_VERSIONS.member,
  offeredAt: null,
  startedAt: null,
  completedAt: null,
  dismissedAt: null,
  lastStep: null,
  ...overrides,
});

const AT = "2026-12-06T10:00:00.000Z";

describe("shouldOffer", () => {
  it("never offers without a row: a membership from before first-run state", () => {
    expect(shouldOffer(null)).toBe(false);
  });

  it("offers a new row, and keeps offering one that was only shown or started", () => {
    expect(shouldOffer(fresh())).toBe(true);
    expect(shouldOffer(fresh({ offeredAt: AT }))).toBe(true);
    expect(shouldOffer(fresh({ offeredAt: AT, startedAt: AT, lastStep: "two" }))).toBe(true);
  });

  it("never offers again once finished or skipped", () => {
    expect(shouldOffer(fresh({ completedAt: AT }))).toBe(false);
    expect(shouldOffer(fresh({ dismissedAt: AT }))).toBe(false);
  });

  it("offers once more when the tour has shipped a new version", () => {
    const old = fresh({ kind: "founder", version: 1, completedAt: AT });
    expect(shouldOffer(old, { founder: 1, member: 1 })).toBe(false);
    expect(shouldOffer(old, { founder: 2, member: 1 })).toBe(true);
    // Only that kind's version counts.
    expect(shouldOffer(fresh({ version: 1, dismissedAt: AT }), { founder: 2, member: 1 })).toBe(
      false,
    );
  });
});

describe("resumesAt", () => {
  it("is the last step of a tour begun and left on this version", () => {
    expect(resumesAt(fresh({ startedAt: AT, lastStep: "search-records" }))).toBe("search-records");
  });

  it("is null for a tour never begun, already finished, or from an older version", () => {
    expect(resumesAt(fresh({ lastStep: "x" }))).toBeNull();
    expect(resumesAt(fresh({ startedAt: AT, completedAt: AT, lastStep: "x" }))).toBeNull();
    expect(
      resumesAt(fresh({ version: 1, startedAt: AT, lastStep: "x" }), { founder: 1, member: 2 }),
    ).toBeNull();
  });
});

describe("offerCopy", () => {
  it("names the workspace, in the founder's and the member's words", () => {
    expect(offerCopy("founder", "Acme", false)).toEqual({
      title: "Welcome to Acme. Take the 3-minute tour?",
      body: null,
      start: "Start tour",
    });
    expect(offerCopy("member", "Globex", false).title).toBe(
      "New to Globex's workspace? Take a 2-minute look around.",
    );
  });

  it("says why it is back when it resumes", () => {
    expect(offerCopy("member", "Globex", true)).toMatchObject({
      title: "Pick up the Globex tour?",
      start: "Resume tour",
    });
  });
});

describe("parsePatch", () => {
  it("accepts the flags and a step", () => {
    expect(
      parsePatch({ org: "acme", kind: "founder", started: true, lastStep: "open-records" }),
    ).toEqual({ org: "acme", kind: "founder", started: true, lastStep: "open-records" });
    expect(parsePatch({ org: "acme", kind: "member", dismissed: true })).toEqual({
      org: "acme",
      kind: "member",
      dismissed: true,
    });
  });

  it("refuses anything else", () => {
    for (const body of [
      null,
      "x",
      {},
      { org: "", kind: "member" },
      { org: "acme" },
      { org: "acme", kind: "operator" },
      { org: "acme", kind: "member", started: false },
      { org: "acme", kind: "member", completed: "yes" },
      { org: "acme", kind: "member", lastStep: "Not A Step" },
      { org: "acme", kind: "member", lastStep: 3 },
      { org: "acme", kind: "member", lastStep: "a".repeat(65) },
    ]) {
      expect(parsePatch(body)).toBeNull();
    }
  });

  it("carries no timestamp from the browser", () => {
    expect(parsePatch({ org: "acme", kind: "member", started: true, startedAt: AT })).toEqual({
      org: "acme",
      kind: "member",
      started: true,
    });
  });
});
