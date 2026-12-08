import { describe, expect, it, vi } from "vitest";

import {
  enabledSsoChoices,
  enabledSsoProvider,
  ssoCallbackPath,
  ssoClient,
  ssoEnabled,
  ssoIssuer,
  ssoProvider,
  ssoRedirectUri,
} from "@/lib/auth/sso-config";
import { oidcEnvNames, SSO_PROVIDERS } from "@/lib/auth/sso-providers";

/**
 * Whether a sign-in provider is configured (#1397, #1843). The properties that
 * matter: an incomplete client is OFF rather than an error (the variables are
 * optional so a deploy without them still boots), the redirect URI comes only
 * from the configured origin, in exactly the shape the provider will compare
 * against — and for Google, the registry changed none of it: the same
 * variable names, the same registered URI.
 */

const BASE = {
  ERSERVER_OPERATOR_TOKEN: "test-operator-token",
  ERWEB_DATABASE_URL: "pglite://memory",
  ERWEB_SESSION_SECRET: "test-session-secret-test-session-secret",
  ERWEB_CREDENTIAL_KEY: "3q2+7wEirykuXBXRO26AY9nbZAqAnDzws76jd2GxwkE=",
};

// `ssoEnabled` refuses to run in an environment that does not parse, so the
// required variables are set; the provider's own are passed per case.
Object.assign(process.env, BASE);

const configured = {
  ERWEB_OIDC_GOOGLE_CLIENT_ID: "client-id.apps.googleusercontent.com",
  ERWEB_OIDC_GOOGLE_CLIENT_SECRET: "client-secret",
  ERWEB_PUBLIC_BASE_URL: "https://dupezero.com",
};

const google = ssoProvider("google");
if (!google) throw new Error("the registry has no google entry");

describe("the Google entry", () => {
  it("reads exactly the variables Google sign-in always read", () => {
    expect(google.env).toEqual({
      clientId: "ERWEB_OIDC_GOOGLE_CLIENT_ID",
      clientSecret: "ERWEB_OIDC_GOOGLE_CLIENT_SECRET",
      issuer: "ERWEB_OIDC_GOOGLE_ISSUER",
      enabled: "ERWEB_GOOGLE_SSO_ENABLED",
    });
  });

  it("is Google's issuer, scopes and account chooser", () => {
    expect(google).toMatchObject({
      label: "Google",
      issuer: "https://accounts.google.com",
      scope: "openid email profile",
      authorizationParams: { prompt: "select_account" },
      requireVerifiedEmail: true,
    });
  });
});

describe("the registry", () => {
  it("gives every entry a URL-safe, unique id and the house env names", () => {
    const ids = SSO_PROVIDERS.map((provider) => provider.id);
    expect(new Set(ids).size).toBe(ids.length);
    for (const provider of SSO_PROVIDERS) {
      expect(provider.id).toMatch(/^[a-z][a-z0-9]{1,31}$/);
      expect(provider.env).toEqual(oidcEnvNames(provider.id));
      const { clientId, clientSecret, issuer, enabled } = provider.env;
      for (const name of [clientId, clientSecret, issuer, enabled]) {
        expect(name.startsWith("NEXT_PUBLIC_")).toBe(false);
      }
    }
  });

  it.each([["microsoft"], ["Google"], ["GOOGLE"], ["constructor"], ["__proto__"], [""]])(
    "has no entry for %j",
    (id) => {
      expect(ssoProvider(id)).toBeNull();
    },
  );
});

describe("ssoClient", () => {
  it("returns the client with the exact registered redirect URI", () => {
    expect(ssoClient(google, configured)).toEqual({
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
    expect(ssoClient(google, source)).toBeNull();
  });

  it("reads the process environment by default, and is off when nothing is set", () => {
    // The unit tier sets none of the OIDC variables.
    delete process.env.ERWEB_OIDC_GOOGLE_CLIENT_ID;
    expect(ssoClient(google)).toBeNull();
  });
});

describe("ssoEnabled — the switch AND a configured client", () => {
  it("is on only when both hold", () => {
    expect(ssoEnabled("google", { ...BASE, ...configured, ERWEB_GOOGLE_SSO_ENABLED: "1" })).toBe(
      true,
    );
    expect(
      ssoEnabled("google", { ...BASE, ...configured, ERWEB_GOOGLE_SSO_ENABLED: "TRUE " }),
    ).toBe(true);
  });

  it.each([
    ["switched off", { ...BASE, ...configured }],
    [
      "switched on with anything but 1 or true",
      { ...BASE, ...configured, ERWEB_GOOGLE_SSO_ENABLED: "yes" },
    ],
    ["switched on with no client", { ...BASE, ERWEB_GOOGLE_SSO_ENABLED: "1" }],
  ])("is off when %s", (_label, source) => {
    expect(ssoEnabled("google", source)).toBe(false);
    expect(enabledSsoProvider("google", source)).toBeNull();
    expect(enabledSsoChoices(source)).toEqual([]);
  });

  it("is off for an id the registry does not have, whatever the environment says", () => {
    const source = {
      ...BASE,
      ERWEB_OIDC_MICROSOFT_CLIENT_ID: "x",
      ERWEB_OIDC_MICROSOFT_CLIENT_SECRET: "y",
      ERWEB_MICROSOFT_SSO_ENABLED: "1",
      ERWEB_PUBLIC_BASE_URL: "https://dupezero.com",
    };
    expect(ssoEnabled("microsoft", source)).toBe(false);
    expect(enabledSsoProvider("microsoft", source)).toBeNull();
  });

  it("offers the enabled providers' id and label, and nothing else", () => {
    const source = { ...BASE, ...configured, ERWEB_GOOGLE_SSO_ENABLED: "1" };
    expect(enabledSsoChoices(source)).toEqual([{ id: "google", label: "Google" }]);
  });
});

describe("ssoRedirectUri", () => {
  it("joins the callback path to a bare https origin", () => {
    expect(ssoRedirectUri(google, "https://dupezero.com")).toBe(
      `https://dupezero.com${ssoCallbackPath(google)}`,
    );
    expect(ssoCallbackPath(google)).toBe("/api/auth/sso/google/callback");
  });

  it("drops a trailing slash rather than doubling it", () => {
    expect(ssoRedirectUri(google, "https://dupezero.com/")).toBe(
      "https://dupezero.com/api/auth/sso/google/callback",
    );
  });

  it("keeps a non-default port, which the registered URI carries too", () => {
    expect(ssoRedirectUri(google, "http://localhost:3000")).toBe(
      "http://localhost:3000/api/auth/sso/google/callback",
    );
    expect(ssoRedirectUri(google, "http://127.0.0.1:3100")).toBe(
      "http://127.0.0.1:3100/api/auth/sso/google/callback",
    );
  });

  it.each([
    ["unset", undefined],
    ["empty", ""],
    ["not a URL", "dupezero.com"],
    // Providers accept plain http only for loopback hosts.
    ["plain http off loopback", "http://dupezero.com"],
    ["another scheme", "ftp://dupezero.com"],
    // A path, query, fragment or credentials would not match the registered URI.
    ["a path", "https://dupezero.com/app"],
    ["a query", "https://dupezero.com/?x=1"],
    ["a fragment", "https://dupezero.com/#top"],
    ["credentials", "https://user@dupezero.com"],
  ])("refuses an origin that is %s", (_label, origin) => {
    expect(ssoRedirectUri(google, origin)).toBeNull();
  });
});

describe("ssoIssuer — the test seam", () => {
  it("is the entry's issuer unless overridden", () => {
    expect(ssoIssuer(google, undefined)?.href).toBe("https://accounts.google.com/");
  });

  it.each([
    ["an https issuer", "https://idp.example/oidc", "https://idp.example/oidc"],
    ["the mock on localhost", "http://localhost:8010/oidc", "http://localhost:8010/oidc"],
    ["the mock on 127.0.0.1", "http://127.0.0.1:8010/oidc", "http://127.0.0.1:8010/oidc"],
  ])("accepts %s", (_label, value, expected) => {
    expect(ssoIssuer(google, value)?.href).toBe(expected);
  });

  it.each([
    ["plain http off loopback", "http://idp.example/oidc"],
    ["not a URL", "accounts.google.com"],
    ["another scheme", "ftp://idp.example"],
  ])("refuses %s", (_label, value) => {
    expect(ssoIssuer(google, value)).toBeNull();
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
    Object.assign(process.env, BASE);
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
