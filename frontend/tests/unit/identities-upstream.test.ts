// @vitest-environment node
import { beforeEach, expect, it, vi } from "vitest";
import { signInMethodsRequest } from "@/lib/bff/identities";
import { upstreamFetch } from "@/lib/bff/upstream";

const state = vi.hoisted(() => ({ cookie: undefined as string | undefined }));
vi.mock("@/lib/env", () => ({ env: () => ({ ERWEB_DATABASE_URL: "postgres://local/test" }) }));
vi.mock("@/lib/auth/sso-config", () => ({ ssoEnabled: () => true }));
vi.mock("next/headers", () => ({
  cookies: () => Promise.resolve({ get: () => state.cookie && { value: state.cookie } }),
}));
vi.mock("@/lib/bff/upstream", () => ({ upstreamFetch: vi.fn() }));

const send = vi.mocked(upstreamFetch);
const url = "http://localhost/api/auth/identities";

beforeEach(() => {
  state.cookie = undefined;
  send.mockReset();
});

it("loads the signed-in account's methods and enabled Google button for Profile", async () => {
  await expect(signInMethodsRequest(new Request(url))).rejects.toMatchObject({ status: 401 });
  expect(send).not.toHaveBeenCalled();
  state.cookie = "existing-session";
  const saved = { has_password: false, identities: [{ id: "method", provider: "google" }] };
  send.mockResolvedValue(Response.json(saved));
  const response = await signInMethodsRequest(new Request(url));
  expect(send).toHaveBeenCalledWith({
    path: "/internal/web/identities",
    authorization: "Session existing-session",
    method: "GET",
    json: undefined,
  });
  expect(await response.json()).toEqual({ ...saved, google_available: true });
  expect(response.headers.get("cache-control")).toBe("no-store");
});

it("returns Rust's removal decision through the existing browser URL", async () => {
  state.cookie = "existing-session";
  const input = { id: "remaining" };
  const refusal = { code: "conflict", message: "the account needs one method" };
  send.mockResolvedValue(Response.json(refusal, { status: 409 }));
  const response = await signInMethodsRequest(
    new Request(url, { method: "DELETE", body: JSON.stringify(input) }),
  );
  expect(send).toHaveBeenCalledWith({
    path: "/internal/web/identities",
    authorization: "Session existing-session",
    method: "DELETE",
    json: input,
  });
  expect(response.status).toBe(409);
  expect(await response.json()).toEqual(refusal);
});
