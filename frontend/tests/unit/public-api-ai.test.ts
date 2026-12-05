/**
 * #1618: the public API's AI operations. Each is in the public contract, and
 * an organization that brought its own model key has it handed to er-server
 * for that one request — and for no other operation.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const keys = vi.hoisted(() => ({
  sealed: new Map<string, string>(),
  lookups: [] as string[],
  broken: false,
}));

vi.mock("@/lib/ai/config", () => ({
  sealedOrgKey: vi.fn((org: string) => {
    keys.lookups.push(org);
    if (keys.broken) return Promise.reject(new Error("the vault would not open"));
    return Promise.resolve(keys.sealed.get(org) ?? null);
  }),
}));

const { AI_OPERATIONS, forwardPublicApi, publicOperation } = await import("@/lib/bff/public-api");

const ENV = {
  ERSERVER_BASE_URL: "http://erserver.test",
  ERSERVER_OPERATOR_TOKEN: "op-token",
  ERWEB_DATABASE_URL: "pglite://memory",
  ERWEB_SESSION_SECRET: "x".repeat(32),
  ERWEB_CREDENTIAL_KEY: Buffer.alloc(32, 7).toString("base64"),
};
const API = "https://api.dupezero.com";
const KEY = "Bearer er_live_customer_key";

function upstream() {
  const fetchMock = vi.fn(() =>
    Promise.resolve(
      new Response(JSON.stringify({ ai_status: "answered" }), {
        status: 200,
        headers: { "content-type": "application/json" },
      }),
    ),
  );
  vi.stubGlobal("fetch", fetchMock);
  return fetchMock;
}

function headersOf(fetchMock: ReturnType<typeof upstream>): Record<string, string> {
  const [, init] = fetchMock.mock.calls[0] as unknown as [URL, RequestInit];
  return init.headers as Record<string, string>;
}

function post(path: string) {
  return forwardPublicApi(
    new Request(`${API}${path}`, {
      method: "POST",
      headers: { authorization: KEY, "content-type": "application/json" },
      body: "{}",
    }),
  );
}

describe("the public AI operations", () => {
  beforeEach(() => {
    for (const [k, v] of Object.entries(ENV)) vi.stubEnv(k, v);
    keys.sealed.clear();
    keys.lookups.length = 0;
    keys.broken = false;
  });
  afterEach(() => {
    vi.unstubAllEnvs();
    vi.unstubAllGlobals();
  });

  it("are every one in the public contract", () => {
    for (const template of AI_OPERATIONS) {
      const concrete = template
        .replace("{org}", "acme")
        .replace("{ds}", "default")
        .replace("{review_id}", "r1");
      expect(publicOperation("POST", concrete)?.template, template).toBe(template);
    }
  });

  it("hand an own-key org's key to er-server for the request", async () => {
    keys.sealed.set("acme", "sk-ant-own");
    const fetchMock = upstream();
    const response = await post("/v1/orgs/acme/datasets/default/reviews/r1/recommend");
    expect(response.status).toBe(200);
    expect(headersOf(fetchMock)["x-er-ai-key"]).toBe("sk-ant-own");
    expect(keys.lookups).toEqual(["acme"]);
  });

  it("send no key for an org on the deployment's key", async () => {
    const fetchMock = upstream();
    await post("/v1/orgs/acme/datasets/default/source-analysis");
    expect(headersOf(fetchMock)["x-er-ai-key"]).toBeUndefined();
  });

  it("never look a key up for any other operation", async () => {
    keys.sealed.set("acme", "sk-ant-own");
    const fetchMock = upstream();
    await post("/v1/orgs/acme/datasets/default/reviews/bulk-resolve");
    expect(headersOf(fetchMock)["x-er-ai-key"]).toBeUndefined();
    expect(keys.lookups).toEqual([]);
  });

  it("forward without a key when the vault fails, rather than answer 500", async () => {
    keys.sealed.set("acme", "sk-ant-own");
    keys.broken = true;
    const fetchMock = upstream();
    const response = await post("/v1/orgs/acme/datasets/default/survivorship/suggest");
    expect(response.status).toBe(200);
    expect(headersOf(fetchMock)["x-er-ai-key"]).toBeUndefined();
  });
});
