// @vitest-environment node
import { beforeEach, describe, expect, it, vi } from "vitest";

import type { EffectiveDatasetAccess } from "@/lib/bff/proxy";

/**
 * The queue's view of what the AI LEFT for people (#1613): er-server's `left`
 * judgements, shaped as the recommendations the inbox already renders, and
 * nothing at all when er-server cannot be read — the pair still shows.
 */

const upstream = vi.hoisted(() => ({
  calls: [] as { path: string; params: string }[],
  items: [] as unknown[],
  fail: false,
}));

vi.mock("@/lib/bff/proxy", () => ({
  forward: vi.fn((_access: unknown, path: string, options: { searchParams: URLSearchParams }) => {
    upstream.calls.push({ path, params: options.searchParams.toString() });
    if (upstream.fail) return Promise.reject(new Error("er-server is down"));
    return Promise.resolve({ items: upstream.items, next_cursor: null });
  }),
}));

const { policyRecommendations, POLICY_REQUESTER } = await import("@/lib/adjudicate/policy");

const ACCESS = {
  org: "acme-dev",
  dataset: "default",
  role: "viewer",
  viaOperator: false,
  identity: { user: { email: "viewer@acme.dev" } },
} as unknown as EffectiveDatasetAccess;

function judgement(over: Record<string, unknown>) {
  return {
    id: "j1",
    review_id: "r1",
    rec_a_key: "crm:1",
    rec_b_key: "crm:2",
    match_probability: 0.7,
    outcome: "left",
    verdict: "match",
    confidence: 0.6,
    reasoning: "The names agree but the emails do not.",
    abstention: null,
    model: "claude-opus-5-5",
    resolution: null,
    decided_by: null,
    overridden_by: null,
    overridden_at: null,
    run_id: null,
    job_id: "job-1",
    created_at: "2026-12-04T03:05:00+00:00",
    ...over,
  };
}

beforeEach(() => {
  upstream.calls.length = 0;
  upstream.items = [];
  upstream.fail = false;
});

describe("the policy's recommendations", () => {
  it("asks er-server for the left judgements of exactly these reviews", async () => {
    await policyRecommendations(ACCESS, ["r1", "r2"]);
    expect(upstream.calls).toHaveLength(1);
    expect(upstream.calls[0]?.path).toBe("/v1/orgs/acme-dev/datasets/default/ai-adjudications");
    const params = new URLSearchParams(upstream.calls[0]?.params);
    expect(params.get("outcome")).toBe("left");
    expect(params.getAll("review_id")).toEqual(["r1", "r2"]);
  });

  it("shapes a left judgement as a recommendation attributed to the policy", async () => {
    upstream.items = [judgement({})];
    const out = await policyRecommendations(ACCESS, ["r1"]);
    expect(out.r1).toMatchObject({
      review_id: "r1",
      verdict: "match",
      confidence: 0.6,
      reasoning: "The names agree but the emails do not.",
      model: "claude-opus-5-5",
      requested_by: POLICY_REQUESTER,
    });
  });

  it("leaves out an abstention — it is not a recommendation", async () => {
    upstream.items = [
      judgement({ verdict: null, confidence: null, reasoning: null, abstention: "refused" }),
    ];
    expect(await policyRecommendations(ACCESS, ["r1"])).toEqual({});
  });

  it("asks nothing for no reviews, and returns nothing when er-server fails", async () => {
    expect(await policyRecommendations(ACCESS, [])).toEqual({});
    expect(upstream.calls).toHaveLength(0);
    upstream.fail = true;
    expect(await policyRecommendations(ACCESS, ["r1"])).toEqual({});
  });
});
