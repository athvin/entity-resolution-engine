// @vitest-environment node
import { beforeEach, expect, it, vi } from "vitest";
import { passwordRequest } from "@/lib/bff/password";
import { upstreamFetch } from "@/lib/bff/upstream";

const state = vi.hoisted(() => ({ cookie: undefined as string | undefined }));
vi.mock("next/headers", () => ({
  cookies: () => Promise.resolve({ get: () => state.cookie && { value: state.cookie } }),
}));
vi.mock("@/lib/bff/upstream", () => ({ upstreamFetch: vi.fn() }));

const send = vi.mocked(upstreamFetch);
function request(body: unknown) {
  return new Request("http://localhost/api/auth", { method: "POST", body: JSON.stringify(body) });
}
beforeEach(() => {
  state.cookie = undefined;
  send.mockReset();
});

it("returns the login redirect and confines the issued token to the cookie", async () => {
  const input = { email: "user@example.test", password: "a fixture" };
  send.mockResolvedValue(Response.json({ redirect: "/workspace", token: "issued-session" }));
  const response = await passwordRequest("login", request(input));
  expect(await response.json()).toEqual({ ok: true, redirect: "/workspace" });
  expect(response.cookies.get("er_session")).toMatchObject({
    value: "issued-session",
    httpOnly: true,
    sameSite: "lax",
    path: "/",
  });
  expect(send).toHaveBeenCalledWith({
    path: "/internal/web/password/login",
    authorization: null,
    method: "POST",
    json: input,
  });
});
it("sends the signed-in session for a change and preserves the Rust refusal", async () => {
  const input = { current_password: "old", new_password: "a replacement" };
  await expect(passwordRequest("change", request(input))).rejects.toMatchObject({ status: 401 });
  expect(send).not.toHaveBeenCalled();
  state.cookie = "existing-session";
  send.mockResolvedValue(
    Response.json(
      { code: "forbidden", message: "that is not your current password" },
      { status: 403 },
    ),
  );
  await expect(passwordRequest("change", request(input))).rejects.toMatchObject({
    status: 403,
    body: { code: "forbidden", message: "that is not your current password" },
  });
  expect(send).toHaveBeenCalledWith({
    path: "/internal/web/password/change",
    authorization: "Session existing-session",
    method: "POST",
    json: input,
  });
});
it("keeps the public reset response and calls Rust without a service credential", async () => {
  const input = { email: "user@example.test" };
  const body = {
    requested: true,
    message: "if that address has an account, a reset link is on its way",
  };
  send.mockResolvedValue(Response.json(body, { status: 202 }));
  const response = await passwordRequest("reset", request(input));
  expect(response.status).toBe(202);
  expect(await response.json()).toEqual(body);
  expect(send).toHaveBeenCalledWith({
    path: "/internal/web/password/reset",
    authorization: null,
    method: "POST",
    json: input,
  });
});
