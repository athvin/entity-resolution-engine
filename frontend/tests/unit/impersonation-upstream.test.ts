// @vitest-environment node
import { beforeEach, expect, it, vi } from "vitest";
import { impersonationRequest } from "@/lib/bff/impersonation";
import { upstreamFetch } from "@/lib/bff/upstream";

const state = vi.hoisted(() => ({ cookie: undefined as string | undefined }));
vi.mock("@/lib/env", () => ({ env: () => ({ ERWEB_DATABASE_URL: "postgres://local/test" }) }));
vi.mock("next/headers", () => ({
  cookies: () => Promise.resolve({ get: () => state.cookie && { value: state.cookie } }),
}));
vi.mock("@/lib/bff/upstream", () => ({ upstreamFetch: vi.fn() }));

const send = vi.mocked(upstreamFetch);
const path = "/internal/web/impersonation";
const url = "http://localhost/api/impersonation";

beforeEach(() => {
  state.cookie = undefined;
  send.mockReset();
});

it("asks Rust to enter the requested view as the signed-in session and returns its decision", async () => {
  const input = { org: "red", role: "viewer" };
  const post = () => new Request(url, { method: "POST", body: JSON.stringify(input) });
  await expect(impersonationRequest(post())).rejects.toMatchObject({ status: 401 });
  expect(send).not.toHaveBeenCalled();

  state.cookie = "existing-session";
  const refusal = { code: "not_found", message: "not found" };
  send.mockResolvedValue(Response.json(refusal, { status: 404 }));
  const result = await impersonationRequest(post());
  expect(send).toHaveBeenCalledWith({
    path,
    method: "POST",
    authorization: "Session existing-session",
    json: input,
  });
  expect(result.status).toBe(404);
  expect(await result.json()).toEqual(refusal);
  expect(result.headers.get("cache-control")).toBe("no-store");
});

it("stops the view for the same session without resubmitting a tenant or role", async () => {
  state.cookie = "existing-session";
  send.mockResolvedValue(Response.json({ ok: true }));
  const result = await impersonationRequest(new Request(url, { method: "DELETE" }));
  expect(send).toHaveBeenCalledWith({
    path,
    method: "DELETE",
    authorization: "Session existing-session",
    json: undefined,
  });
  expect(await result.json()).toEqual({ ok: true });
});
