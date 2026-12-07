// @vitest-environment node
import { beforeEach, describe, expect, it, vi } from "vitest";

import type { AiResolved } from "@/lib/ai/resolve";
import type { EffectiveOrgAccess } from "@/lib/bff/proxy";

/**
 * A pair's recommendation through er-server (#1716): the web app no longer
 * calls the model. It asks `POST …/recommend`, hands over an org's own key and
 * nothing else, stores what comes back for the inbox, and an abstention stores
 * nothing.
 */

const state = vi.hoisted(() => {
  const forwarded: { path: string; options: Record<string, unknown> }[] = [];
  const saved: unknown[] = [];
  const answer: Record<string, unknown> = {};
  return { forwarded, saved, answer };
});

vi.mock("@/lib/bff/proxy", () => {
  class BffFailure extends Error {
    constructor(
      public status: number,
      public code: string,
      message: string,
    ) {
      super(message);
    }
  }
  return {
    BffFailure,
    forward: vi.fn((_access: unknown, path: string, options: Record<string, unknown>) => {
      state.forwarded.push({ path, options });
      return Promise.resolve(state.answer);
    }),
  };
});

vi.mock("@/lib/adjudicate/store", () => ({
  saveRecommendation: vi.fn((...args: unknown[]) => {
    state.saved.push(args);
    return Promise.resolve({ stored: true });
  }),
}));

const { adjudicateReview } = await import("@/lib/adjudicate/run");

const ACCESS = {
  org: "acme-dev",
  role: "steward",
  identity: { user: { email: "steward@acme.dev" } },
} as unknown as EffectiveOrgAccess;

function ai(keySource: "org" | "deployment"): AiResolved {
  return {
    ok: true,
    provider: "anthropic",
    apiKey: `sk-${keySource}`,
    baseUrl: undefined,
    model: "m",
    keySource,
  };
}

beforeEach(() => {
  state.forwarded.length = 0;
  state.saved.length = 0;
  Object.assign(state.answer, {
    verdict: "match",
    confidence: 0.86,
    reasoning: "Same email.",
    abstention: null,
    match_probability: 0.81,
    model: "claude-opus-5-5",
  });
});

describe("a pair's recommendation", () => {
  it("asks er-server, as a steward, and stores what it answers", async () => {
    await adjudicateReview(ACCESS, "acme-dev", "default", "r/1", ai("deployment"));
    expect(state.forwarded).toEqual([
      {
        path: "/v1/orgs/acme-dev/datasets/default/reviews/r%2F1/recommend",
        options: { method: "POST", role: "steward", aiKey: undefined },
      },
    ]);
    expect(state.saved).toEqual([
      [
        "acme-dev",
        "default",
        "r/1",
        { verdict: "match", confidence: 0.86, reasoning: "Same email." },
        { model: "claude-opus-5-5", matchProbability: 0.81, requestedBy: "steward@acme.dev" },
      ],
    ]);
  });

  it("hands over an org's own key, and only that", async () => {
    await adjudicateReview(ACCESS, "acme-dev", "default", "r1", ai("org"));
    expect(state.forwarded[0]?.options.aiKey).toBe("sk-org");
  });

  it("stores nothing for an abstention, and says so", async () => {
    Object.assign(state.answer, {
      verdict: null,
      confidence: null,
      reasoning: null,
      abstention: "refused",
    });
    await expect(
      adjudicateReview(ACCESS, "acme-dev", "default", "r1", ai("deployment")),
    ).rejects.toThrow("did not return a usable recommendation");
    expect(state.saved).toHaveLength(0);
  });
});
