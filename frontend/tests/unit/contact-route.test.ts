import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { GET, POST } from "@/app/api/contact/route";

const upstreamFetch = vi.hoisted(() => vi.fn());
vi.mock("@/lib/bff/upstream", () => ({ upstreamFetch }));
vi.mock("@/lib/env", () => ({
  env: () => ({ ERSERVER_OPERATOR_TOKEN: "fixture-operator" }),
  publicBaseUrl: () => "https://dupezero.test",
}));

const submission = {
  id: "06989b26-da18-45a0-a941-da0baf822c4d",
  topic: "support",
  name: "Sam",
  email: "sam@example.com",
  message: "How can I retrieve my results?",
};

function post(body: unknown, origin = "https://dupezero.test") {
  return POST(
    new Request("https://dupezero.test/api/contact", {
      method: "POST",
      headers: { origin, "content-type": "application/json" },
      body: JSON.stringify(body),
    }),
  );
}

describe("website contact intake", () => {
  beforeEach(() => {
    vi.stubEnv("ERWEB_CONTACT_INTAKE_ENABLED", "1");
    upstreamFetch.mockReset();
  });

  afterEach(() => vi.unstubAllEnvs());

  it("publishes availability and issues a receipt only after the control plane accepts it", async () => {
    expect(await GET().json()).toEqual({ enabled: true });
    upstreamFetch.mockResolvedValueOnce(new Response(null, { status: 202 }));
    const response = await post(submission);
    expect(response.status).toBe(202);
    expect(await response.json()).toEqual({ receipt: submission.id });
    expect(upstreamFetch).toHaveBeenCalledWith({
      path: "/v1/email",
      method: "POST",
      authorization: "Bearer fixture-operator",
      json: { to: "support@dupezero.com", template: "website_contact", params: submission },
    });
  });

  it("rejects disabled, cross-origin, unsafe, oversized and invalid submissions before relaying", async () => {
    expect((await post(submission, "https://other.test")).status).toBe(403);
    expect((await post({ ...submission, to: "unrelated@example.com" })).status).toBe(422);
    expect(
      (await post({ ...submission, email: "sam@example.com\r\nCc: other@example.com" })).status,
    ).toBe(422);
    expect((await post({ ...submission, message: "x".repeat(20_000) })).status).toBe(413);
    vi.stubEnv("ERWEB_CONTACT_INTAKE_ENABLED", "");
    expect(await GET().json()).toEqual({ enabled: false });
    expect((await post(submission)).status).toBe(503);
    expect(upstreamFetch).not.toHaveBeenCalled();
  });

  it("surfaces a failed enqueue and a reused ID without claiming acceptance", async () => {
    upstreamFetch
      .mockRejectedValueOnce(new Error("request failed"))
      .mockResolvedValueOnce(new Response(null, { status: 409 }));
    expect((await post(submission)).status).toBe(503);
    expect((await post(submission)).status).toBe(409);
  });
});
