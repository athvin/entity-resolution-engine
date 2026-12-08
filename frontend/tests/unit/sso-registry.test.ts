// @vitest-environment node
import { createServer, type Server } from "node:http";
import type { AddressInfo } from "node:net";

import { and, eq } from "drizzle-orm";
import { afterAll, beforeAll, describe, expect, it, vi } from "vitest";

import type { SsoProvider } from "@/lib/auth/sso-providers";

import { handleOidc } from "../mock-erserver/oidc.mjs";

/**
 * A second sign-in provider is ONE registry entry plus its environment
 * (#1843 acceptance): no route, router or page edit.
 *
 * "acme" below is that entry, added the only way a real one would be — to
 * `SSO_PROVIDERS` — and configured only through `ERWEB_OIDC_ACME_*` and
 * `ERWEB_ACME_SSO_ENABLED`. Everything else is the production code path:
 * the real `[provider]` start and callback route handlers, real
 * `openid-client` discovery, PKCE, a token exchange and an RS256 ID token
 * checked against the mock IdP's JWKS (`tests/mock-erserver/oidc.mjs`, served
 * here on an ephemeral port), the real first-sign-in router, Join, and a real
 * (PGlite) database. Only the browser's two hops are played by `fetch`.
 *
 * The entry deliberately differs from Google's where a provider may: it does
 * not refuse an unverified email outright (so the router's own gate is what
 * stops one), it sends no `prompt`, and its mapper passes an `hd` claim
 * through — which must buy it nothing.
 */

process.env.ERWEB_DATABASE_URL = "pglite://memory";
process.env.ERWEB_SESSION_SECRET = "test-session-secret-test-session-secret";
process.env.ERWEB_CREDENTIAL_KEY = "3q2+7wEirykuXBXRO26AY9nbZAqAnDzws76jd2GxwkE=";
process.env.ERSERVER_OPERATOR_TOKEN = "test-operator-token";
process.env.ERWEB_PUBLIC_BASE_URL = "http://localhost:3100";
process.env.ERWEB_SELF_SERVE_SIGNUP_ENABLED = "1";
delete process.env.ERWEB_TEST_FIXTURES;
delete process.env.ERWEB_STAFF_GOOGLE_DOMAIN;

const issuerHook = vi.hoisted(() => ({ calls: 0, reject: false }));

vi.mock("@/lib/auth/sso-providers", async (importOriginal) => {
  const real = await importOriginal<typeof import("@/lib/auth/sso-providers")>();
  const acme: SsoProvider = {
    id: "acme",
    label: "Acme ID",
    // Never reached: ERWEB_OIDC_ACME_ISSUER points at the mock.
    issuer: "https://id.acme.invalid",
    env: real.oidcEnvNames("acme"),
    scope: "openid email profile",
    authorizationParams: {},
    requireVerifiedEmail: false,
    mapClaims: (token) =>
      typeof token.sub === "string" && typeof token.email === "string"
        ? {
            subject: token.sub,
            email: token.email.trim().toLowerCase(),
            emailVerified: token.email_verified === true,
            name: typeof token.name === "string" ? token.name : null,
            hd: typeof token.hd === "string" ? token.hd : null,
          }
        : null,
    validateIssuer: (token, discovered) => {
      issuerHook.calls += 1;
      return !issuerHook.reject && token.iss === discovered;
    },
  };
  return { ...real, SSO_PROVIDERS: [...real.SSO_PROVIDERS, acme] };
});

const { db, schema } = await import("@/lib/db");
const { enabledSsoChoices } = await import("@/lib/auth/sso-config");
const { readPendingIdentity, PENDING_IDENTITY_COOKIE } =
  await import("@/lib/auth/pending-identity");
const { joinableInvites, joinInvites } = await import("@/lib/auth/join");
const { createInvite } = await import("@/lib/bff/members");
const { selfServeSignupEnabled } = await import("@/lib/auth/signup-flags");
const start = await import("@/app/api/auth/sso/[provider]/start/route");
const callback = await import("@/app/api/auth/sso/[provider]/callback/route");
const { NextRequest } = await import("next/server");

const APP = "http://localhost:3100";
let idp: Server;

const params = (provider: string) => ({ params: Promise.resolve({ provider }) });

interface Account {
  sub: string;
  email: string;
  email_verified?: boolean;
  hd?: string;
  name?: string;
}

/** The start route's redirect, and the attempt cookie it set. */
async function begin(provider: string, query = "") {
  const response = await start.GET(
    new NextRequest(`${APP}/api/auth/sso/${provider}/start${query}`),
    params(provider),
  );
  expect(response.status).toBe(302);
  return {
    authorize: new URL(response.headers.get("location") ?? ""),
    attempt: response.cookies.get(`er_sso_${provider}`)?.value ?? "",
  };
}

/** The browser at the IdP: the mock's account chooser, then back to our callback. */
async function choose(authorize: URL, account: Account): Promise<URL> {
  const chosen = Buffer.from(JSON.stringify(account)).toString("base64url");
  const answer = await fetch(authorize, {
    redirect: "manual",
    headers: { cookie: `mock_oidc=${chosen}` },
  });
  expect(answer.status).toBe(302);
  return new URL(answer.headers.get("location") ?? "");
}

/** The callback route, with the cookie the browser would send it. */
async function land(provider: string, back: URL, cookie: string) {
  const response = await callback.GET(
    new NextRequest(back.href, { headers: { cookie } }),
    params(provider),
  );
  expect(response.status).toBe(303);
  return {
    target: response.headers.get("location"),
    session: response.cookies.get("er_session")?.value ?? "",
    pending: response.cookies.get(PENDING_IDENTITY_COOKIE)?.value ?? "",
  };
}

/** One whole sign-in through a provider. */
async function signIn(provider: string, account: Account, query = "") {
  const { authorize, attempt } = await begin(provider, query);
  const back = await choose(authorize, account);
  return land(provider, back, `er_sso_${provider}=${attempt}`);
}

async function auditRows(action: string) {
  const database = await db();
  const rows = await database.select().from(schema.audit).where(eq(schema.audit.action, action));
  return rows.map((row) => row.detail);
}

beforeAll(async () => {
  idp = createServer((req, res) => {
    const port = (idp.address() as AddressInfo).port;
    const url = new URL(req.url ?? "/", `http://localhost:${String(port)}`);
    void handleOidc(req, res, url, port).then((answered) => {
      if (answered) return;
      res.writeHead(404);
      res.end();
    });
  });
  await new Promise<void>((resolve) => idp.listen(0, "127.0.0.1", resolve));
  const issuer = `http://localhost:${String((idp.address() as AddressInfo).port)}/oidc`;

  Object.assign(process.env, {
    // Google: the existing entry, on its existing variables.
    ERWEB_GOOGLE_SSO_ENABLED: "1",
    ERWEB_OIDC_GOOGLE_ISSUER: issuer,
    ERWEB_OIDC_GOOGLE_CLIENT_ID: "mock-google-client",
    ERWEB_OIDC_GOOGLE_CLIENT_SECRET: "mock-google-secret",
    // The second provider: env only.
    ERWEB_ACME_SSO_ENABLED: "1",
    ERWEB_OIDC_ACME_ISSUER: issuer,
    ERWEB_OIDC_ACME_CLIENT_ID: "mock-second-client",
    ERWEB_OIDC_ACME_CLIENT_SECRET: "mock-second-secret",
  });

  const database = await db();
  await database.insert(schema.orgsRegistry).values({ org: "acme-co", displayName: "Acme Co" });
  await database
    .insert(schema.users)
    .values({ id: "u-pw", email: "pw@acme.test", passwordHash: "x", displayName: "Password" });
});

afterAll(async () => {
  await new Promise((resolve) => idp.close(resolve));
  delete process.env.ERWEB_GOOGLE_SSO_ENABLED;
  delete process.env.ERWEB_OIDC_GOOGLE_ISSUER;
  delete process.env.ERWEB_OIDC_GOOGLE_CLIENT_ID;
  delete process.env.ERWEB_OIDC_GOOGLE_CLIENT_SECRET;
  delete process.env.ERWEB_ACME_SSO_ENABLED;
  delete process.env.ERWEB_OIDC_ACME_ISSUER;
  delete process.env.ERWEB_OIDC_ACME_CLIENT_ID;
  delete process.env.ERWEB_OIDC_ACME_CLIENT_SECRET;
});

describe("a provider added by registry entry and environment alone", () => {
  it("is offered beside Google, in registry order, and opens self-serve signup", () => {
    expect(enabledSsoChoices()).toEqual([
      { id: "google", label: "Google" },
      { id: "acme", label: "Acme ID" },
    ]);
    expect(selfServeSignupEnabled()).toBe(true);
  });

  it("starts at its own client, redirect URI and scopes, with PKCE", async () => {
    const { authorize, attempt } = await begin("acme");
    expect(authorize.pathname).toMatch(/\/oidc\/authorize$/);
    const query = authorize.searchParams;
    expect(query.get("client_id")).toBe("mock-second-client");
    expect(query.get("redirect_uri")).toBe(`${APP}/api/auth/sso/acme/callback`);
    expect(query.get("scope")).toBe("openid email profile");
    expect(query.get("code_challenge_method")).toBe("S256");
    expect(query.get("prompt")).toBeNull();
    expect(attempt).not.toBe("");
  });

  it("routes a verified newcomer to /welcome, holding the identity as acme's", async () => {
    const result = await signIn("acme", {
      sub: "acme-founder",
      email: "Founder@Acme.test",
      email_verified: true,
      name: "Fran",
    });
    expect(result.target).toBe("/welcome");
    expect(result.session).toBe("");
    expect(readPendingIdentity(result.pending)).toEqual({
      provider: "acme",
      sub: "acme-founder",
      email: "founder@acme.test",
      hd: null,
      name: "Fran",
      invite: null,
    });
    expect(issuerHook.calls).toBeGreaterThan(0);
  });

  it("joins an invited address, then signs the same account back in by (acme, subject)", async () => {
    const invite = await createInvite("acme-co", "joiner@acme.test", "steward", "pw@acme.test");
    const first = await signIn("acme", { sub: "acme-joiner", email: "joiner@acme.test" });
    expect(first.target).toBe("/join");
    const held = readPendingIdentity(first.pending);
    expect(held?.provider).toBe("acme");
    if (!held) throw new Error("no pending identity");
    const { live } = await joinableInvites(held);
    expect(live.map((row) => row.invite_id)).toEqual([invite.invite_id]);
    const joined = await joinInvites(held, [invite.invite_id]);

    const database = await db();
    const identities = await database
      .select()
      .from(schema.identities)
      .where(eq(schema.identities.userId, joined.userId));
    expect(identities.map((row) => [row.provider, row.subject])).toEqual([["acme", "acme-joiner"]]);

    const again = await signIn("acme", { sub: "acme-joiner", email: "joiner@acme.test" });
    expect(again.target).toBe("/acme-co");
    expect(again.session).not.toBe("");
    expect(await auditRows("auth.login")).toContainEqual({ method: "acme" });
  });

  it("runs no email-based step on an address it has not verified", async () => {
    await createInvite("acme-co", "unverified@acme.test", "admin", "pw@acme.test");
    const invited = await signIn("acme", {
      sub: "acme-unverified",
      email: "unverified@acme.test",
      email_verified: false,
    });
    expect(invited).toMatchObject({ target: "/login?error=sso_unverified", session: "" });
    expect(readPendingIdentity(invited.pending)).toBeNull();

    // Nor does it learn that a password account holds the address.
    const taken = await signIn("acme", {
      sub: "acme-squatter",
      email: "pw@acme.test",
      email_verified: false,
    });
    expect(taken.target).toBe("/login?error=sso_unverified");
    expect(await auditRows("auth.first_signin")).toContainEqual({
      provider: "acme",
      path: "unverified",
      org: null,
    });

    const database = await db();
    const written = await database
      .select()
      .from(schema.identities)
      .where(
        and(eq(schema.identities.provider, "acme"), eq(schema.identities.subject, "acme-squatter")),
      );
    expect(written).toEqual([]);
  });

  it("is never staff, whatever hd its claims carry", async () => {
    const result = await signIn("acme", {
      sub: "acme-ops",
      email: "ops@dupezero.com",
      email_verified: true,
      hd: "dupezero.com",
    });
    expect(result.target).not.toBe("/admin");
    expect(result.session).toBe("");
  });

  it("refuses the token when the entry's issuer hook does", async () => {
    issuerHook.reject = true;
    try {
      const result = await signIn("acme", { sub: "acme-hooked", email: "hooked@acme.test" });
      expect(result).toMatchObject({ target: "/login?error=sso_state", session: "", pending: "" });
      expect(await auditRows("auth.sso.failed")).toContainEqual({
        provider: "acme",
        reason: "token_invalid",
      });
    } finally {
      issuerHook.reject = false;
    }
  });

  it("cannot complete an attempt begun at another provider", async () => {
    // A genuine Google attempt and a genuine code for it, replayed at acme's
    // callback under acme's cookie name: the seal is Google's, so acme reads
    // no attempt at all.
    const google = await begin("google");
    const back = await choose(google.authorize, { sub: "g-replay", email: "replay@acme.test" });
    const replayed = new URL(`${APP}/api/auth/sso/acme/callback${back.search}`);
    const result = await land("acme", replayed, `er_sso_acme=${google.attempt}`);
    expect(result).toMatchObject({ target: "/login?error=sso_state", session: "" });
    expect(await auditRows("auth.sso.failed")).toContainEqual({
      provider: "acme",
      reason: "state_missing",
    });
  });

  it("still signs Google in as Google, beside it", async () => {
    const result = await signIn("google", {
      sub: "g-founder",
      email: "g-founder@acme.test",
      email_verified: true,
    });
    expect(result.target).toBe("/welcome");
    expect(readPendingIdentity(result.pending)?.provider).toBe("google");
  });

  it("disappears — routes 404, no button — when its switch is off", async () => {
    process.env.ERWEB_ACME_SSO_ENABLED = "0";
    try {
      expect(enabledSsoChoices()).toEqual([{ id: "google", label: "Google" }]);
      const startResponse = await start.GET(
        new NextRequest(`${APP}/api/auth/sso/acme/start`),
        params("acme"),
      );
      const callbackResponse = await callback.GET(
        new NextRequest(`${APP}/api/auth/sso/acme/callback?code=x&state=y`),
        params("acme"),
      );
      expect(startResponse.status).toBe(404);
      expect(callbackResponse.status).toBe(404);
    } finally {
      process.env.ERWEB_ACME_SSO_ENABLED = "1";
    }
  });
});
