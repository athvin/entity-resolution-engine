import { describe, expect, it, vi } from "vitest";

import {
  GOOGLE_CALLBACK_PATH,
  googleOidcClient,
  googleRedirectUri,
} from "@/lib/auth/google-config";

/**
 * Whether Google sign-in is configured (#1397). The two properties that matter:
 * an incomplete client is OFF rather than an error (the variables are optional
 * so a deploy without them still boots), and the redirect URI comes only from
 * the configured origin, in exactly the shape Google will compare against.
 */

const configured = {
  ERWEB_OIDC_GOOGLE_CLIENT_ID: "client-id.apps.googleusercontent.com",
  ERWEB_OIDC_GOOGLE_CLIENT_SECRET: "client-secret",
  ERWEB_PUBLIC_BASE_URL: "https://dupezero.com",
};

describe("googleOidcClient", () => {
  it("returns the client with the exact registered redirect URI", () => {
    expect(googleOidcClient(configured)).toEqual({
      clientId: "client-id.apps.googleusercontent.com",
      clientSecret: "client-secret",
      redirectUri: "https://dupezero.com/api/auth/sso/google/callback",
    });
  });

  it.each([
    ["no client id", { ...configured, ERWEB_OIDC_GOOGLE_CLIENT_ID: undefined }],
    ["no client secret", { ...configured, ERWEB_OIDC_GOOGLE_CLIENT_SECRET: undefined }],
    // Secrets Manager entries are seeded with "" for a value set out of band.
    ["an empty client id", { ...configured, ERWEB_OIDC_GOOGLE_CLIENT_ID: "" }],
    ["a blank client secret", { ...configured, ERWEB_OIDC_GOOGLE_CLIENT_SECRET: "  " }],
    ["no public origin", { ...configured, ERWEB_PUBLIC_BASE_URL: undefined }],
    ["an unusable public origin", { ...configured, ERWEB_PUBLIC_BASE_URL: "dupezero.com" }],
  ])("is off with %s", (_label, source) => {
    expect(googleOidcClient(source)).toBeNull();
  });

  it("reads the process environment by default, and is off when nothing is set", () => {
    // The unit tier sets none of the OIDC variables.
    delete process.env.ERWEB_OIDC_GOOGLE_CLIENT_ID;
    process.env.ERSERVER_OPERATOR_TOKEN ??= "test-operator-token";
    process.env.ERWEB_DATABASE_URL ??= "pglite://memory";
    process.env.ERWEB_SESSION_SECRET ??= "test-session-secret-test-session-secret";
    process.env.ERWEB_CREDENTIAL_KEY ??= "3q2+7wEirykuXBXRO26AY9nbZAqAnDzws76jd2GxwkE=";
    expect(googleOidcClient()).toBeNull();
  });
});

describe("googleRedirectUri", () => {
  it("joins the callback path to a bare https origin", () => {
    expect(googleRedirectUri("https://dupezero.com")).toBe(
      `https://dupezero.com${GOOGLE_CALLBACK_PATH}`,
    );
  });

  it("drops a trailing slash rather than doubling it", () => {
    expect(googleRedirectUri("https://dupezero.com/")).toBe(
      "https://dupezero.com/api/auth/sso/google/callback",
    );
  });

  it("keeps a non-default port, which the registered URI carries too", () => {
    expect(googleRedirectUri("http://localhost:3000")).toBe(
      "http://localhost:3000/api/auth/sso/google/callback",
    );
    expect(googleRedirectUri("http://127.0.0.1:3100")).toBe(
      "http://127.0.0.1:3100/api/auth/sso/google/callback",
    );
  });

  it.each([
    ["unset", undefined],
    ["empty", ""],
    ["not a URL", "dupezero.com"],
    // Google accepts plain http only for loopback hosts.
    ["plain http off loopback", "http://dupezero.com"],
    ["another scheme", "ftp://dupezero.com"],
    // A path, query, fragment or credentials would not match the registered URI.
    ["a path", "https://dupezero.com/app"],
    ["a query", "https://dupezero.com/?x=1"],
    ["a fragment", "https://dupezero.com/#top"],
    ["credentials", "https://user@dupezero.com"],
  ])("refuses an origin that is %s", (_label, origin) => {
    expect(googleRedirectUri(origin)).toBeNull();
  });
});

describe("ERWEB_STAFF_GOOGLE_DOMAIN", () => {
  it.each([
    ["unset", undefined, "dupezero.com"],
    ["set in mixed case with padding", " DupeZero.COM ", "dupezero.com"],
  ])("is the staff domain when %s", async (_label, value, expected) => {
    // env() caches its first parse for the process, so each case reads a
    // fresh module instance.
    vi.resetModules();
    if (value === undefined) delete process.env.ERWEB_STAFF_GOOGLE_DOMAIN;
    else process.env.ERWEB_STAFF_GOOGLE_DOMAIN = value;
    try {
      const { env } = await import("@/lib/env");
      expect(env().ERWEB_STAFF_GOOGLE_DOMAIN).toBe(expected);
    } finally {
      delete process.env.ERWEB_STAFF_GOOGLE_DOMAIN;
    }
  });
});
