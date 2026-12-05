// @vitest-environment node
import { beforeEach, describe, expect, it, vi } from "vitest";

/**
 * The source-analysis route (#1614): what it forwards to er-server, and the
 * one thing it adds — an org's own model key, for that request only.
 *
 * The statements that matter: a body carrying a field for a cell value is
 * refused here rather than forwarded; an org on the deployment's key sends no
 * key at all; an org with its own key has it handed over, and only then.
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
      return Promise.resolve({ ai_status: "answered" });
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

const { POST } = await import("@/app/api/orgs/[org]/datasets/[ds]/sources/analysis/route");

function call(body: unknown) {
  return POST(
    new Request("http://local/api/orgs/acme-dev/datasets/default/sources/analysis", {
      method: "POST",
      body: JSON.stringify(body),
    }),
    { params: Promise.resolve({ org: "acme-dev", ds: "default" }) },
  );
}

const SAMPLE = {
  sample: {
    row_count: 2,
    columns: [{ name: "eml", fill_rate: 1, distinct_ratio: 1, shapes: ["a@a.a"] }],
  },
};

beforeEach(() => {
  state.forwarded.length = 0;
  state.ai = { ok: false, reason: "AI is off" };
});

describe("the source-analysis route", () => {
  it("forwards a delivered source or a sample to er-server as a steward", async () => {
    expect((await call({ source: "crm" })).status).toBe(200);
    expect((await call(SAMPLE)).status).toBe(200);
    expect(state.forwarded.map((f) => f.path)).toEqual([
      "/v1/orgs/acme-dev/datasets/default/source-analysis",
      "/v1/orgs/acme-dev/datasets/default/source-analysis",
    ]);
    expect(state.forwarded[0]?.options).toMatchObject({
      method: "POST",
      role: "steward",
      body: { source: "crm" },
    });
  });

  it("refuses a body with anywhere to put a value", async () => {
    const smuggled = {
      sample: {
        row_count: 1,
        columns: [{ name: "eml", fill_rate: 1, shapes: [], samples: ["jane@acme.com"] }],
      },
    };
    expect((await call(smuggled)).status).toBe(422);
    expect((await call({})).status).toBe(422);
    expect((await call({ source: "crm", sample: SAMPLE.sample })).status).toBe(422);
    expect(state.forwarded).toHaveLength(0);
  });

  it("hands over an org's own key for this request, and no key otherwise", async () => {
    await call(SAMPLE);
    expect(state.forwarded[0]?.options.aiKey).toBeUndefined();

    state.ai = { ok: true, apiKey: "sk-deployment", keySource: "deployment", model: "m" };
    await call(SAMPLE);
    expect(state.forwarded[1]?.options.aiKey).toBeUndefined();

    state.ai = { ok: true, apiKey: "sk-own", keySource: "org", model: "m" };
    await call(SAMPLE);
    expect(state.forwarded[2]?.options.aiKey).toBe("sk-own");
  });
});
