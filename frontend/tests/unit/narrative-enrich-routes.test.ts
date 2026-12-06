// @vitest-environment node
import { beforeEach, describe, expect, it, vi } from "vitest";

/**
 * The profile narrative and record enrichment through er-server (#1718): the
 * web routes no longer call the model. Each asks er-server with the session's
 * authorization, sends only WHICH profile or record — never the profile or the
 * record itself — hands over an own-key org's key and nothing else, and answers
 * the screen in the shape it already reads.
 */

type Ai =
  | { ok: true; apiKey: string; baseUrl: undefined; model: string; keySource: "org" | "deployment" }
  | { ok: false; reason: string };

interface State {
  forwarded: { path: string; options: Record<string, unknown> }[];
  answers: Map<string, unknown>;
  ai: Ai;
}

const state = vi.hoisted((): State => ({
  forwarded: [],
  answers: new Map(),
  ai: {
    ok: true,
    apiKey: "sk-deployment",
    baseUrl: undefined,
    model: "m",
    keySource: "deployment",
  },
}));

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
    forward: vi.fn((_access: unknown, path: string, options: Record<string, unknown> = {}) => {
      state.forwarded.push({ path, options });
      const method = typeof options.method === "string" ? options.method : "GET";
      const key = `${method} ${path}`;
      if (!state.answers.has(key)) throw new Error(`unexpected upstream call: ${key}`);
      return Promise.resolve(state.answers.get(key));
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

const narrativeRoute = await import("@/app/api/orgs/[org]/datasets/[ds]/profile/explain/route");
const enrichRoute = await import("@/app/api/orgs/[org]/datasets/[ds]/enrich/route");

const BASE = "/v1/orgs/acme-dev/datasets/default";
const PARAMS = { params: Promise.resolve({ org: "acme-dev", ds: "default" }) };

function post(body: unknown): Request {
  return new Request("http://local/x", { method: "POST", body: JSON.stringify(body) });
}

beforeEach(() => {
  state.forwarded.length = 0;
  state.answers.clear();
  state.ai = {
    ok: true,
    apiKey: "sk-deployment",
    baseUrl: undefined,
    model: "m",
    keySource: "deployment",
  };
});

describe("the profile narrative", () => {
  it("names the profile to narrate, as a viewer, and answers prose and drafts", async () => {
    state.answers.set(`POST ${BASE}/profile/explain`, {
      summary: "Mostly complete.",
      blocking: ["email"],
      abstention: null,
      model: "m",
    });
    const ask = { subject: "raw", source: "crm", tier: 2 };
    const response = await narrativeRoute.POST(post(ask), PARAMS);
    expect(response.status).toBe(200);
    expect(await response.json()).toEqual({ summary: "Mostly complete.", blocking: ["email"] });
    expect(state.forwarded).toEqual([
      {
        path: `${BASE}/profile/explain`,
        options: { method: "POST", role: "viewer", body: ask, aiKey: undefined },
      },
    ]);
  });

  it("hands over an own-key org's key", async () => {
    state.ai = { ok: true, apiKey: "sk-own", baseUrl: undefined, model: "m", keySource: "org" };
    state.answers.set(`POST ${BASE}/profile/explain`, {
      summary: "x",
      blocking: [],
      abstention: null,
      model: "m",
    });
    await narrativeRoute.POST(post({ subject: "standardized", tier: 1 }), PARAMS);
    expect(state.forwarded[0]?.options.aiKey).toBe("sk-own");
  });

  it("reads an abstention as no narrative", async () => {
    state.answers.set(`POST ${BASE}/profile/explain`, {
      summary: null,
      blocking: [],
      abstention: "refused",
      model: "m",
    });
    const response = await narrativeRoute.POST(post({ subject: "golden", tier: 1 }), PARAMS);
    expect(response.status).toBe(502);
    expect(await response.json()).toEqual({ detail: "the model did not return a narrative" });
  });

  it("refuses a malformed request before asking anything", async () => {
    const response = await narrativeRoute.POST(post({ subject: "everything", tier: 3 }), PARAMS);
    expect(response.status).toBe(422);
    expect(state.forwarded).toEqual([]);
  });
});

describe("record enrichment", () => {
  it("names the record, as a steward, and answers the screen's shape", async () => {
    state.answers.set(`POST ${BASE}/golden-records/e%2F1/enrich`, {
      suggestions: [{ field: "addr_unit", value: "Suite 410", reason: "Implied." }],
      refused: false,
      model: "m",
    });
    const response = await enrichRoute.POST(post({ entity_id: "e/1" }), PARAMS);
    expect(response.status).toBe(200);
    expect(await response.json()).toEqual({
      suggestions: [{ field: "addr_unit", value: "Suite 410", reason: "Implied." }],
      refused: false,
    });
    expect(state.forwarded).toEqual([
      {
        path: `${BASE}/golden-records/e%2F1/enrich`,
        options: { method: "POST", role: "steward", aiKey: undefined },
      },
    ]);
  });

  it("passes a refusal through as an empty, refused result", async () => {
    state.answers.set(`POST ${BASE}/golden-records/e1/enrich`, {
      suggestions: [],
      refused: true,
      model: "m",
    });
    const response = await enrichRoute.POST(post({ entity_id: "e1" }), PARAMS);
    expect(await response.json()).toEqual({ suggestions: [], refused: true });
  });

  it("says why AI is unavailable without asking er-server", async () => {
    state.ai = { ok: false, reason: "AI is switched off for this organization" };
    const response = await enrichRoute.POST(post({ entity_id: "e1" }), PARAMS);
    expect(response.status).toBe(503);
    expect(state.forwarded).toEqual([]);
  });
});
