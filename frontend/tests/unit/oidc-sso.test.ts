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

const sso = await import("@/lib/auth/oidc-sso");
const { ssoEnabled, ssoProvider } = await import("@/lib/auth/sso-config");
const start = await import("@/app/api/auth/sso/[provider]/start/route");
const callback = await import("@/app/api/auth/sso/[provider]/callback/route");
const { NextRequest } = await import("next/server");

const google = ssoProvider("google");
if (!google) throw new Error("the registry has no google entry");
const params = (provider: string) => ({ params: Promise.resolve({ provider }) });

describe("the feature flag", () => {
  it("keeps a fully configured client off", () => {
    expect(ssoEnabled("google")).toBe(false);
  });

  it("makes both of Google's routes 404 while off", async () => {
    const startResponse = await start.GET(
      new NextRequest("http://local/api/auth/sso/google/start"),
      params("google"),
    );
    const callbackResponse = await callback.GET(
      new NextRequest("http://local/api/auth/sso/google/callback?code=x&state=y"),
      params("google"),
    );
    expect(startResponse.status).toBe(404);
    expect(callbackResponse.status).toBe(404);
  });

  it("answers 404 for a provider the registry does not have", async () => {
    process.env.ERWEB_GOOGLE_SSO_ENABLED = "1";
    try {
      for (const id of ["microsoft", "Google", "..", "constructor"]) {
        const startResponse = await start.GET(
          new NextRequest(`http://local/api/auth/sso/${id}/start`),
          params(id),
        );
        const callbackResponse = await callback.GET(
          new NextRequest(`http://local/api/auth/sso/${id}/callback?code=x&state=y`),
          params(id),
        );
        expect(startResponse.status).toBe(404);
        expect(callbackResponse.status).toBe(404);
      }
    } finally {
      delete process.env.ERWEB_GOOGLE_SSO_ENABLED;
    }
  });
});

describe("the attempt cookie", () => {
  it("is Google's own cookie, by the name it always had", () => {
    expect(sso.attemptCookieName(google)).toBe("er_sso_google");
    expect(sso.SSO_COOKIE_PATH).toBe("/api/auth/sso");
  });
});

describe("completeSignIn, before any network", () => {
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
    const outcome = await sso.completeSignIn(
      google,
      new URLSearchParams("code=c&state=s"),
      undefined,
    );
    expect(outcome).toMatchObject({ ok: false, code: "sso_state", reason: "state_missing" });
  });

  it("fails with sso_state when the state does not match the attempt", async () => {
    const { seal } = await import("@/lib/auth/sealed-cookie");
    const cookie = seal("sso-google", pending, 60);
    const outcome = await sso.completeSignIn(
      google,
      new URLSearchParams("code=c&state=tampered"),
      cookie,
    );
    expect(outcome).toMatchObject({ ok: false, code: "sso_state", reason: "state_mismatch" });
  });

  it("reads back only a cookie it sealed itself, for this provider", async () => {
    const { seal } = await import("@/lib/auth/sealed-cookie");
    expect(sso.readPendingSso(google, seal("sso-google", pending, 60))).toEqual(pending);
    expect(sso.readPendingSso(google, seal("pending-identity", pending, 60))).toBeNull();
    // An attempt sealed for another provider does not open as Google's, nor
    // Google's as another's: the provider is bound into the seal.
    expect(sso.readPendingSso(google, seal("sso-acme", pending, 60))).toBeNull();
    expect(sso.readPendingSso({ id: "acme" }, seal("sso-google", pending, 60))).toBeNull();
  });
});
