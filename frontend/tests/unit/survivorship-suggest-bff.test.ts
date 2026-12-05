// @vitest-environment node
import { beforeEach, describe, expect, it, vi } from "vitest";

/**
 * The survivorship suggestion route (#1617): it forwards a draft, or nothing
 * for the active config, and adds one thing — an org's own model key, for that
 * request only.
 */

const state = vi.hoisted(() => {
  const ai: Record<string, unknown> = { ok: false, reason: "AI is off" };
  const forwarded: { path: string; options: Record<string, unknown> }[] = [];
  return { forwarded, ai };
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
    requireDatasetAccess: vi.fn(() => Promise.resolve({ org: "acme-dev", role: "steward" })),
    forward: vi.fn((_access: unknown, path: string, options: Record<string, unknown>) => {
      state.forwarded.push({ path, options });
      return Promise.resolve({ ai_status: "answered", rules: [], trust: null });
    }),
    respond: async (run: () => Promise<Response>) => {
      try {
        return await run();
      } catch (error) {
        const failure = error as { status?: number; message: string };
        return Response.json({ detail: failure.message }, { status: failure.status ?? 500 });
      }
    },
  };
});

vi.mock("@/lib/ai/config", () => ({
  resolveAiConfig: vi.fn(() => Promise.resolve(state.ai)),
}));

const { POST } = await import("@/app/api/orgs/[org]/datasets/[ds]/survivorship/suggest/route");

function call(body: unknown) {
  return POST(
    new Request("http://local/api/orgs/acme-dev/datasets/default/survivorship/suggest", {
      method: "POST",
      body: JSON.stringify(body),
    }),
    { params: Promise.resolve({ org: "acme-dev", ds: "default" }) },
  );
}

beforeEach(() => {
  state.forwarded.length = 0;
  state.ai = { ok: false, reason: "AI is off" };
});

describe("the survivorship suggestion route", () => {
  it("forwards a draft, or nothing for the active config, as a steward", async () => {
    expect((await call({ yaml: "tenant: acme\n" })).status).toBe(200);
    expect((await call({})).status).toBe(200);
    expect(state.forwarded[0]?.path).toBe(
      "/v1/orgs/acme-dev/datasets/default/survivorship/suggest",
    );
    expect(state.forwarded[0]?.options).toMatchObject({
      method: "POST",
      role: "steward",
      body: { yaml: "tenant: acme\n" },
    });
    expect(state.forwarded[1]?.options.body).toEqual({});
  });

  it("refuses anything but a draft", async () => {
    expect((await call({ yaml: "x", values: ["jane@acme.com"] })).status).toBe(422);
    expect((await call({ yaml: "" })).status).toBe(422);
    expect(state.forwarded).toHaveLength(0);
  });

  it("hands over an org's own key for this request, and no key otherwise", async () => {
    state.ai = { ok: true, apiKey: "sk-deployment", keySource: "deployment", model: "m" };
    await call({});
    expect(state.forwarded[0]?.options.aiKey).toBeUndefined();
    state.ai = { ok: true, apiKey: "sk-own", keySource: "org", model: "m" };
    await call({});
    expect(state.forwarded[1]?.options.aiKey).toBe("sk-own");
  });
});
