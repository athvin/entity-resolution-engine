/**
 * #1527: the public API's door. The web app is the only thing between the
 * internet and er-server for an API call, so its allowlist is pinned here:
 * only public-contract operations, only the caller's own key, never the
 * operator token, nothing from a browser session.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { forwardPublicApi, publicOperation, PUBLIC_OPERATION_COUNT } =
  await import("@/lib/bff/public-api");

const ENV = {
  ERSERVER_BASE_URL: "http://erserver.test",
  ERSERVER_OPERATOR_TOKEN: "op-token",
  ERWEB_DATABASE_URL: "pglite://memory",
  ERWEB_SESSION_SECRET: "x".repeat(32),
  ERWEB_CREDENTIAL_KEY: Buffer.alloc(32, 7).toString("base64"),
};
const API = "https://api.dupezero.com";
const KEY = "Bearer er_live_customer_key";

function upstream(status: number, body: unknown, headers: Record<string, string> = {}) {
  const fetchMock = vi.fn(() =>
    Promise.resolve(
      new Response(JSON.stringify(body), {
        status,
        headers: { "content-type": "application/json", ...headers },
      }),
    ),
  );
  vi.stubGlobal("fetch", fetchMock);
  return fetchMock;
}

/** The (url, init) of the one upstream call. */
function sent(fetchMock: ReturnType<typeof upstream>) {
  expect(fetchMock).toHaveBeenCalledTimes(1);
  const [url, init] = fetchMock.mock.calls[0] as unknown as [URL, RequestInit];
  return { url: String(url), init, headers: init.headers as Record<string, string> };
}

describe("publicOperation", () => {
  it("knows the public contract, and only its /v1 operations", () => {
    expect(PUBLIC_OPERATION_COUNT).toBeGreaterThan(50);
    expect(publicOperation("GET", "/v1/orgs/acme/usage")?.template).toBe("/v1/orgs/{org}/usage");
    expect(publicOperation("POST", "/v1/orgs/acme/datasets/default/records/ingest")).not.toBeNull();
  });

  it("refuses what the public contract leaves out", () => {
    // Operator-only: purging an org exists on er-server, not in the contract.
    expect(publicOperation("DELETE", "/v1/orgs/acme")).toBeNull();
    // The attempt channel and the platform-wide operator reads.
    expect(publicOperation("GET", "/v1/internal/attempts/a1")).toBeNull();
    expect(publicOperation("POST", "/v1/email")).toBeNull();
    expect(publicOperation("GET", "/v1/jobs")).toBeNull();
    expect(publicOperation("GET", "/v1/orgs")).toBeNull();
    // A real path with the wrong method, and a parameter that would span two
    // segments.
    expect(publicOperation("DELETE", "/v1/orgs/acme/usage")).toBeNull();
    expect(publicOperation("GET", "/v1/orgs/acme/extra/usage")).toBeNull();
    expect(publicOperation("GET", "/v1/orgs/acme/../../v1/email")).toBeNull();
  });
});

describe("forwardPublicApi", () => {
  beforeEach(() => {
    for (const [k, v] of Object.entries(ENV)) vi.stubEnv(k, v);
  });
  afterEach(() => {
    vi.unstubAllEnvs();
    vi.unstubAllGlobals();
  });

  it("forwards a public call with the caller's own key and nothing from a session", async () => {
    const fetchMock = upstream(
      200,
      { records: 812 },
      {
        "x-er-snapshot": "12",
        "set-cookie": "leak=1",
      },
    );
    const response = await forwardPublicApi(
      new Request(`${API}/v1/orgs/acme/usage?detail=1`, {
        headers: {
          authorization: KEY,
          cookie: "er_session=abc",
          "x-acting-user": "someone@example.com",
        },
      }),
    );
    const call = sent(fetchMock);
    expect(call.url).toBe("http://erserver.test/v1/orgs/acme/usage?detail=1");
    expect(call.headers.authorization).toBe(KEY);
    expect(call.headers).not.toHaveProperty("cookie");
    expect(call.headers).not.toHaveProperty("x-acting-user");
    expect(response.status).toBe(200);
    await expect(response.json()).resolves.toEqual({ records: 812 });
    expect(response.headers.get("x-er-snapshot")).toBe("12");
    expect(response.headers.get("set-cookie")).toBeNull();
    expect(response.headers.get("cache-control")).toBe("no-store");
  });

  it("passes a write's body, its content type and its idempotency key through", async () => {
    const fetchMock = upstream(202, { accepted: 1 }, { "idempotent-replayed": "true" });
    const body = JSON.stringify({ records: [{ id: "1" }] });
    const response = await forwardPublicApi(
      new Request(`${API}/v1/orgs/acme/datasets/default/records/ingest`, {
        method: "POST",
        body,
        headers: {
          authorization: KEY,
          "content-type": "application/json",
          "idempotency-key": "batch-7",
        },
      }),
    );
    const call = sent(fetchMock);
    expect(call.init.method).toBe("POST");
    expect(call.headers["content-type"]).toBe("application/json");
    expect(call.headers["idempotency-key"]).toBe("batch-7");
    expect(response.headers.get("idempotent-replayed")).toBe("true");
    expect(await new Response(call.init.body).text()).toBe(body);
    expect(response.status).toBe(202);
  });

  it("keeps er-server's status and error body as the contract states them", async () => {
    upstream(402, { detail: "allowance and buffer used" });
    const response = await forwardPublicApi(
      new Request(`${API}/v1/orgs/acme/datasets/default/records/ingest`, {
        method: "POST",
        body: "{}",
        headers: { authorization: KEY, "content-type": "application/json" },
      }),
    );
    expect(response.status).toBe(402);
    await expect(response.json()).resolves.toEqual({ detail: "allowance and buffer used" });
  });

  it("refuses an operation outside the contract without asking er-server", async () => {
    const fetchMock = upstream(200, {});
    const response = await forwardPublicApi(
      new Request(`${API}/v1/email`, { method: "POST", headers: { authorization: KEY } }),
    );
    expect(response.status).toBe(404);
    await expect(response.json()).resolves.toEqual({
      detail: "no POST /v1/email in the public API",
    });
    expect(fetchMock).not.toHaveBeenCalled();
  });

  it("refuses a call with no key", async () => {
    const fetchMock = upstream(200, {});
    const response = await forwardPublicApi(new Request(`${API}/v1/orgs/acme/usage`));
    expect(response.status).toBe(401);
    expect(fetchMock).not.toHaveBeenCalled();
  });

  it("refuses the platform's operator token exactly as er-server refuses a bad key", async () => {
    const fetchMock = upstream(200, {});
    const response = await forwardPublicApi(
      new Request(`${API}/v1/orgs/acme/usage`, { headers: { authorization: "Bearer op-token" } }),
    );
    expect(response.status).toBe(401);
    // Word for word er-server's answer to an unknown key, so the door does not
    // confirm a guess.
    await expect(response.json()).resolves.toEqual({ detail: "invalid credential" });
    expect(fetchMock).not.toHaveBeenCalled();
  });

  it("answers 502 in the contract's shape when er-server cannot be reached", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn(() => Promise.reject(new Error("ECONNREFUSED"))),
    );
    const errors = vi.spyOn(console, "error").mockImplementation(() => undefined);
    const response = await forwardPublicApi(
      new Request(`${API}/v1/orgs/acme/usage`, { headers: { authorization: KEY } }),
    );
    expect(response.status).toBe(502);
    await expect(response.json()).resolves.toEqual({
      detail: "the API is unavailable; retry shortly",
    });
    errors.mockRestore();
  });
});
