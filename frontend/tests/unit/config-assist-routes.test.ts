// @vitest-environment node
import { beforeEach, describe, expect, it, vi } from "vitest";

/**
 * The config studio's assistants through er-server (#1717): the web routes no
 * longer call the model. Each asks er-server with the session's authorization,
 * hands over an own-key org's key and nothing else, and answers the studio in
 * the shape it already reads. A draft is stored as a draft version here, never
 * published; a starter is merged over the published config first.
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
    requireDatasetAccess: vi.fn(() => Promise.resolve({ org: "acme-dev", role: "admin" })),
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

const explainRoute = await import("@/app/api/orgs/[org]/datasets/[ds]/config/explain/route");
const draftRoute = await import("@/app/api/orgs/[org]/datasets/[ds]/config/draft-from-prose/route");
const starterRoute = await import("@/app/api/orgs/[org]/datasets/[ds]/config/starter/route");

const BASE = "/v1/orgs/acme-dev/datasets/default/config";
const PARAMS = { params: Promise.resolve({ org: "acme-dev", ds: "default" }) };
const PUBLISHED = "tenant: acme\nsources:\n  crm:\n    columns:\n      email: email_address\n";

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

describe("explaining a rule", () => {
  it("asks er-server with the rule only, as a viewer, and answers in the studio's shape", async () => {
    state.answers.set(`POST ${BASE}/explain`, {
      block: "thresholds",
      explanation: "Pairs above 0.95 merge.",
      abstention: null,
      model: "claude-opus-5-5",
    });
    const rule = { block: "thresholds", rule: "thresholds:\n  auto_merge: 0.95" };
    const response = await explainRoute.POST(post(rule), PARAMS);
    expect(response.status).toBe(200);
    expect(await response.json()).toEqual({
      block: "thresholds",
      explanation: "Pairs above 0.95 merge.",
    });
    expect(state.forwarded).toEqual([
      {
        path: `${BASE}/explain`,
        options: { method: "POST", role: "viewer", body: rule, aiKey: undefined },
      },
    ]);
  });

  it("hands over an own-key org's key, and nothing else", async () => {
    state.ai = { ok: true, apiKey: "sk-own", baseUrl: undefined, model: "m", keySource: "org" };
    state.answers.set(`POST ${BASE}/explain`, {
      block: "blocking",
      explanation: "x",
      abstention: null,
      model: "m",
    });
    await explainRoute.POST(post({ block: "blocking", rule: "blocking: []" }), PARAMS);
    expect(state.forwarded[0]?.options.aiKey).toBe("sk-own");
  });

  it("reads an abstention as no explanation, never a blank panel", async () => {
    state.answers.set(`POST ${BASE}/explain`, {
      block: "blocking",
      explanation: null,
      abstention: "refused",
      model: "m",
    });
    const response = await explainRoute.POST(post({ block: "blocking", rule: "x" }), PARAMS);
    expect(response.status).toBe(502);
    expect(await response.json()).toEqual({ detail: "the model did not return an explanation" });
  });

  it("refuses an unknown block before anything is asked", async () => {
    const response = await explainRoute.POST(post({ block: "sources", rule: "x" }), PARAMS);
    expect(response.status).toBe(422);
    expect(state.forwarded).toEqual([]);
  });

  it("says why AI is unavailable without asking er-server", async () => {
    state.ai = { ok: false, reason: "AI is switched off for this organization" };
    const response = await explainRoute.POST(post({ block: "blocking", rule: "x" }), PARAMS);
    expect(response.status).toBe(503);
    expect(state.forwarded).toEqual([]);
  });
});

describe("drafting a change", () => {
  it("stores er-server's checked document as a draft version, never publishing it", async () => {
    state.answers.set(`POST ${BASE}/draft`, {
      drafted: true,
      yaml: "tenant: acme\nsources: {}\nthresholds: { auto_merge: 0.97 }\n",
      summary: "Raised auto_merge to 0.97.",
      model: "m",
    });
    state.answers.set(`POST ${BASE}/versions`, { version: 2, state: "draft" });
    const response = await draftRoute.POST(post({ instruction: "raise auto_merge" }), PARAMS);
    expect(response.status).toBe(201);
    expect(await response.json()).toEqual({
      drafted: true,
      summary: "Raised auto_merge to 0.97.",
      version: { version: 2, state: "draft" },
    });
    expect(state.forwarded.map((f) => [f.path, f.options.role, f.options.body])).toEqual([
      [`${BASE}/draft`, "admin", { instruction: "raise auto_merge" }],
      [
        `${BASE}/versions`,
        "admin",
        { yaml: "tenant: acme\nsources: {}\nthresholds: { auto_merge: 0.97 }\n" },
      ],
    ]);
  });

  it("answers an unchanged config as declined, with the model's reason, and stores nothing", async () => {
    state.answers.set(`POST ${BASE}/draft`, {
      drafted: false,
      yaml: null,
      summary: "Which threshold did you mean?",
      model: "m",
    });
    const response = await draftRoute.POST(post({ instruction: "change it" }), PARAMS);
    expect(response.status).toBe(200);
    expect(await response.json()).toEqual({
      drafted: false,
      reason: "Which threshold did you mean?",
    });
    expect(state.forwarded).toHaveLength(1);
  });
});

describe("a starter config", () => {
  it("merges er-server's matching blocks over the published config, as a draft", async () => {
    state.answers.set(`POST ${BASE}/starter`, {
      drafted: true,
      yaml: "comparisons:\n  email: { levels: [exact] }\n",
      summary: "Compare email exactly.",
      model: "m",
    });
    state.answers.set(`GET ${BASE}`, { yaml: PUBLISHED });
    state.answers.set(`POST ${BASE}/versions`, { version: 3, state: "draft" });
    const response = await starterRoute.POST(post(null), PARAMS);
    expect(response.status).toBe(201);
    expect(await response.json()).toEqual({
      summary: "Compare email exactly.",
      version: { version: 3, state: "draft" },
    });
    const stored = state.forwarded.at(-1)?.options.body as { yaml: string };
    expect(stored.yaml).toContain("email_address");
    expect(stored.yaml).toContain("comparisons:");
    expect(state.forwarded[0]).toEqual({
      path: `${BASE}/starter`,
      options: { method: "POST", role: "admin", aiKey: undefined },
    });
  });
});
