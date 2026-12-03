/**
 * #1522: an upstream 402 (the org's record allowance and its soft buffer are
 * used) reaches the client as itself, `allowance_reached`, instead of the
 * blanket 502 "internal" every unmapped status used to become.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { EffectiveOrgAccess } from "@/lib/bff/proxy";

vi.mock("@/lib/auth/session", () => ({ identityFromCookies: vi.fn() }));

const { BffFailure, forward } = await import("@/lib/bff/proxy");

const ENV = {
  ERSERVER_BASE_URL: "http://erserver.test",
  ERSERVER_OPERATOR_TOKEN: "op-token",
  ERWEB_DATABASE_URL: "pglite://memory",
  ERWEB_SESSION_SECRET: "x".repeat(32),
  ERWEB_CREDENTIAL_KEY: Buffer.alloc(32, 7).toString("base64"),
};

const ACCESS = {
  identity: { user: { email: "op@example.test" }, impersonating: false },
  org: "acme",
  role: "admin",
  viaOperator: true,
} as unknown as EffectiveOrgAccess;

describe("an upstream 402", () => {
  beforeEach(() => {
    for (const [k, v] of Object.entries(ENV)) vi.stubEnv(k, v);
  });
  afterEach(() => {
    vi.unstubAllEnvs();
    vi.unstubAllGlobals();
  });

  it("is allowance_reached with the server's own words, not a 502", async () => {
    const detail =
      "org 'acme' holds 1100 connected records: its allowance of 1000 and the 10% buffer above it (to 1100) are used";
    vi.stubGlobal(
      "fetch",
      vi.fn(() =>
        Promise.resolve(
          new Response(JSON.stringify({ detail }), {
            status: 402,
            headers: { "content-type": "application/json" },
          }),
        ),
      ),
    );
    const failure = await forward(ACCESS, "/v1/orgs/acme/datasets/default/records/ingest", {
      method: "POST",
      body: {},
    }).catch((error: unknown) => error);
    expect(failure).toBeInstanceOf(BffFailure);
    const bff = failure as InstanceType<typeof BffFailure>;
    expect(bff.status).toBe(402);
    expect(bff.body.code).toBe("allowance_reached");
    expect(bff.body.message).toBe(detail);
  });
});
