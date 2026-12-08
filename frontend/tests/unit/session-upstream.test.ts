// @vitest-environment node
import { beforeEach, describe, expect, it, vi } from "vitest";
import { destroySession, identityFromToken } from "@/lib/auth/session";
import { upstreamFetch } from "@/lib/bff/upstream";

vi.mock("@/lib/env", () => ({ env: () => ({ ERWEB_DATABASE_URL: "postgres://local/test" }) }));
vi.mock("@/lib/bff/upstream", () => ({ upstreamFetch: vi.fn() }));

const fetchSession = vi.mocked(upstreamFetch);
const call = { path: "/internal/web/session", authorization: "Session test-cookie" };
const identity = {
  sessionId: "test-session",
  user: {
    id: "staff",
    email: "staff@example.test",
    displayName: "Staff",
    isSuperAdmin: true,
    superAdminSource: "manual",
  },
  memberships: [{ org: "workspace", role: "admin" }],
};

describe("Postgres browser session adapter", () => {
  beforeEach(() => {
    fetchSession.mockReset();
  });

  it("forwards the opaque cookie and preserves the identity returned by Rust", async () => {
    fetchSession.mockResolvedValue(Response.json({ ...identity, impersonating: null }));
    await expect(identityFromToken("test-cookie")).resolves.toEqual({
      ...identity,
      impersonating: null,
    });
    expect(fetchSession).toHaveBeenCalledWith(call);
  });

  it("converts the acting session expiry to the Date expected by server callers", async () => {
    const acting = { org: "workspace", role: "steward", expiresAt: "2030-01-01T00:00:00.000Z" };
    fetchSession.mockResolvedValue(Response.json({ ...identity, impersonating: acting }));
    await expect(identityFromToken("test-cookie")).resolves.toEqual({
      ...identity,
      impersonating: { ...acting, expiresAt: new Date(acting.expiresAt) },
    });
  });

  it("treats a refused cookie as signed out and propagates a store outage", async () => {
    fetchSession.mockResolvedValueOnce(new Response(null, { status: 401 }));
    await expect(identityFromToken("test-cookie")).resolves.toBeNull();
    fetchSession.mockResolvedValueOnce(new Response(null, { status: 503 }));
    await expect(identityFromToken("test-cookie")).rejects.toThrow("resolve");
  });

  it("waits for revocation and surfaces a failed logout", async () => {
    fetchSession.mockResolvedValueOnce(new Response(null, { status: 204 }));
    await expect(destroySession("test-cookie")).resolves.toBeUndefined();
    expect(fetchSession).toHaveBeenCalledWith({ ...call, method: "DELETE" });
    fetchSession.mockResolvedValueOnce(new Response(null, { status: 503 }));
    await expect(destroySession("test-cookie")).rejects.toThrow("revoke");
  });
});
