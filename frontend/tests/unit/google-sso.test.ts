// @vitest-environment node
import { describe, expect, it } from "vitest";

process.env.ERWEB_SESSION_SECRET = "test-session-secret-test-session-secret";
process.env.ERWEB_DATABASE_URL = "pglite://memory";
process.env.ERWEB_CREDENTIAL_KEY = "3q2+7wEirykuXBXRO26AY9nbZAqAnDzws76jd2GxwkE=";
process.env.ERSERVER_OPERATOR_TOKEN = "test-operator-token";
// Configured but switched OFF: the flag alone must keep the feature away.
process.env.ERWEB_OIDC_GOOGLE_CLIENT_ID = "client";
process.env.ERWEB_OIDC_GOOGLE_CLIENT_SECRET = "secret";
process.env.ERWEB_PUBLIC_BASE_URL = "https://dupezero.com";
delete process.env.ERWEB_GOOGLE_SSO_ENABLED;

const sso = await import("@/lib/auth/google-sso");
const start = await import("@/app/api/auth/sso/google/start/route");
const callback = await import("@/app/api/auth/sso/google/callback/route");
const { NextRequest } = await import("next/server");

describe("the feature flag", () => {
  it("keeps a fully configured client off", () => {
    expect(sso.googleSsoEnabled()).toBe(false);
  });

  it("makes both routes 404 while off", async () => {
    const startResponse = await start.GET(
      new NextRequest("http://local/api/auth/sso/google/start"),
    );
    const callbackResponse = await callback.GET(
      new NextRequest("http://local/api/auth/sso/google/callback?code=x&state=y"),
    );
    expect(startResponse.status).toBe(404);
    expect(callbackResponse.status).toBe(404);
  });
});

describe("googleIssuer — the test seam", () => {
  it("is Google's issuer unless overridden", () => {
    expect(sso.googleIssuer(undefined)?.href).toBe("https://accounts.google.com/");
  });

  it.each([
    ["an https issuer", "https://idp.example/oidc", "https://idp.example/oidc"],
    ["the mock on localhost", "http://localhost:8010/oidc", "http://localhost:8010/oidc"],
    ["the mock on 127.0.0.1", "http://127.0.0.1:8010/oidc", "http://127.0.0.1:8010/oidc"],
  ])("accepts %s", (_label, value, expected) => {
    expect(sso.googleIssuer(value)?.href).toBe(expected);
  });

  it.each([
    ["plain http off loopback", "http://idp.example/oidc"],
    ["not a URL", "accounts.google.com"],
    ["another scheme", "ftp://idp.example"],
  ])("refuses %s", (_label, value) => {
    expect(sso.googleIssuer(value)).toBeNull();
  });
});

describe("completeGoogleSignIn, before any network", () => {
  const pending = {
    state: "the-state",
    nonce: "the-nonce",
    verifier: "v".repeat(43),
    next: null,
    invite: null,
    intent: "login" as const,
    linkUserId: null,
  };

  it("fails with sso_state when the attempt cookie is missing (a reused callback)", async () => {
    const outcome = await sso.completeGoogleSignIn(
      new URLSearchParams("code=c&state=s"),
      undefined,
    );
    expect(outcome).toMatchObject({ ok: false, code: "sso_state", reason: "state_missing" });
  });

  it("fails with sso_state when the state does not match the attempt", async () => {
    const { seal } = await import("@/lib/auth/sealed-cookie");
    const cookie = seal("sso-google", pending, 60);
    const outcome = await sso.completeGoogleSignIn(
      new URLSearchParams("code=c&state=tampered"),
      cookie,
    );
    expect(outcome).toMatchObject({ ok: false, code: "sso_state", reason: "state_mismatch" });
  });

  it("reads back only a cookie it sealed itself", async () => {
    const { seal } = await import("@/lib/auth/sealed-cookie");
    expect(sso.readPendingSso(seal("sso-google", pending, 60))).toEqual(pending);
    expect(sso.readPendingSso(seal("pending-identity", pending, 60))).toBeNull();
  });
});
