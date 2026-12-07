import "server-only";
import * as oidc from "openid-client";
import { z } from "zod";

import { env } from "@/lib/env";
import { googleOidcClient, type GoogleOidcClient } from "./google-config";
import { seal, unseal } from "./sealed-cookie";

/**
 * Sign in with Google: the OIDC authorization-code flow with PKCE, run directly
 * in the BFF with `openid-client` v6 (#1399, frontend-design §2.4).
 *
 * This module owns the protocol and nothing else. It never decides who a
 * person is to the product — the callback route does that with what this
 * returns, and an unknown Google account goes to the first-sign-in router
 * (#1400) rather than being matched to anyone here.
 *
 * What it checks, all of it before a claim is believed:
 *
 * - **state** — the value sent to Google comes back unchanged (CSRF on the
 *   callback). Held in a sealed cookie, never in a query parameter we wrote.
 * - **PKCE** — the code is only redeemable with the verifier, which never left
 *   this server unencrypted, so a code intercepted in the redirect is useless.
 * - **nonce** — the ID token was minted for THIS attempt (replay).
 * - **the ID token** — `iss` is the issuer discovered, `aud` our client id,
 *   `exp`/`iat` current; and its signature against the issuer's JWKS
 *   (`enableNonRepudiationChecks`), which OIDC Core makes optional over TLS
 *   and this flow does anyway.
 * - **email_verified === true** — an unverified address is never a basis for
 *   anything downstream (invite matching, the staff domain).
 */

export const GOOGLE_ISSUER = "https://accounts.google.com";

/** The attempt's cookie: one per browser, scoped to the SSO routes only. */
export const SSO_COOKIE = "er_sso_google";
export const SSO_COOKIE_PATH = "/api/auth/sso";
export const SSO_COOKIE_MAX_AGE = 10 * 60;
const SSO_PURPOSE = "sso-google";

/** The codes `/login?error=` understands; each has one sentence of copy. */
export type SsoErrorCode =
  "sso_state" | "sso_unverified" | "sso_disabled" | "sso_unavailable" | "sso_no_access";

/** Why an attempt failed, for the audit row. Never a token, never an email. */
export type SsoFailureReason =
  | "state_missing"
  | "state_mismatch"
  | "idp_error"
  | "code_rejected"
  | "token_invalid"
  | "email_unverified"
  | "claims_missing"
  | "idp_unreachable"
  | "account_disabled"
  | "link_session_mismatch"
  | "link_taken"
  | "no_account";

const pendingShape = z.object({
  state: z.string().min(1),
  nonce: z.string().min(1),
  verifier: z.string().min(43),
  next: z.string().nullable(),
  invite: z.string().nullable(),
  intent: z.enum(["login", "link"]),
  linkUserId: z.string().nullable(),
});

/** What the start route wrote and the callback reads back. */
export type PendingSso = z.infer<typeof pendingShape>;

/** The verified claims the rest of the app may use. */
export interface GoogleClaims {
  /** Google's stable account id — the only thing an identity is keyed on. */
  readonly sub: string;
  /** Lowercased. Verified (`email_verified === true`) or we never get here. */
  readonly email: string;
  /** The Workspace domain, or null for a consumer account. */
  readonly hd: string | null;
  readonly name: string | null;
  /** Always true here — an unverified address is refused before claims exist —
   * and carried anyway so the staff test (#1401) checks it itself rather than
   * trusting every caller to have. */
  readonly emailVerified: boolean;
}

export type SsoOutcome =
  | { ok: true; claims: GoogleClaims; pending: PendingSso }
  | { ok: false; code: SsoErrorCode; reason: SsoFailureReason; pending: PendingSso | null };

/** Google sign-in is offered only when switched on AND fully configured. */
export function googleSsoEnabled(): boolean {
  try {
    return env().ERWEB_GOOGLE_SSO_ENABLED && googleOidcClient() !== null;
  } catch {
    // An environment that does not parse is not one to start an OAuth flow in;
    // the first real request reports the parse error itself.
    return false;
  }
}

/**
 * The issuer to discover: Google's, unless the test seam names another.
 * The seam is honoured only as https, or plain http on a loopback host — the
 * mock IdP — so it cannot quietly point a deployment at a plaintext issuer.
 */
export function googleIssuer(override: string | undefined): URL | null {
  if (!override) return new URL(GOOGLE_ISSUER);
  let url: URL;
  try {
    url = new URL(override);
  } catch {
    return null;
  }
  const loopback = url.hostname === "localhost" || url.hostname === "127.0.0.1";
  if (url.protocol === "https:" || (url.protocol === "http:" && loopback)) return url;
  return null;
}

// Discovery is cached per process, keyed on what it was discovered for, and
// dropped on failure so an outage at boot is not remembered forever. Stashed
// on globalThis for the reason src/lib/db/index.ts gives: Next keeps separate
// module graphs, and two caches would mean two discoveries.
const stash = globalThis as {
  __erGoogleOidc?: { key: string; config: Promise<oidc.Configuration> };
};

function configuration(client: GoogleOidcClient): Promise<oidc.Configuration> {
  const issuer = googleIssuer(env().ERWEB_OIDC_GOOGLE_ISSUER);
  if (!issuer) return Promise.reject(new Error("ERWEB_OIDC_GOOGLE_ISSUER is not usable"));
  const key = `${issuer.href}|${client.clientId}`;
  if (stash.__erGoogleOidc?.key === key) return stash.__erGoogleOidc.config;
  const execute: ((config: oidc.Configuration) => void)[] = [oidc.enableNonRepudiationChecks];
  // Plain http is reachable only through googleIssuer's loopback rule above —
  // the mock IdP in the Playwright tier. openid-client marks this function
  // deprecated "only to make it stand out", which is the point: this is the
  // one place it is used, and nothing outside a loopback issuer can reach it.
  if (issuer.protocol === "http:") {
    // eslint-disable-next-line @typescript-eslint/no-deprecated -- loopback test IdP only; see above
    execute.push(oidc.allowInsecureRequests);
  }
  const config = oidc.discovery(issuer, client.clientId, client.clientSecret, undefined, {
    execute,
    timeout: 10,
  });
  stash.__erGoogleOidc = { key, config };
  config.catch(() => {
    if (stash.__erGoogleOidc?.config === config) delete stash.__erGoogleOidc;
  });
  return config;
}

/** The redirect to Google, and the sealed attempt cookie that goes with it. */
export async function beginGoogleSignIn(options: {
  next: string | null;
  invite: string | null;
  intent: "login" | "link";
  linkUserId: string | null;
}): Promise<{ url: URL; cookie: string }> {
  const client = googleOidcClient();
  if (!client) throw new Error("Google sign-in is not configured");
  const config = await configuration(client);
  const verifier = oidc.randomPKCECodeVerifier();
  const pending: PendingSso = {
    state: oidc.randomState(),
    nonce: oidc.randomNonce(),
    verifier,
    next: options.next,
    invite: options.invite,
    intent: options.intent,
    linkUserId: options.linkUserId,
  };
  const url = oidc.buildAuthorizationUrl(config, {
    redirect_uri: client.redirectUri,
    scope: "openid email profile",
    // Always show the account chooser: someone signed into several Google
    // accounts must pick deliberately, and "link" must never silently reuse
    // whichever account the browser happened to be on.
    prompt: "select_account",
    state: pending.state,
    nonce: pending.nonce,
    code_challenge: await oidc.calculatePKCECodeChallenge(verifier),
    code_challenge_method: "S256",
  });
  return { url, cookie: seal(SSO_PURPOSE, pending, SSO_COOKIE_MAX_AGE) };
}

/** Read the attempt cookie back; null when absent, forged or expired. */
export function readPendingSso(cookie: string | undefined): PendingSso | null {
  return unseal(SSO_PURPOSE, cookie, pendingShape);
}

function classify(error: unknown): { code: SsoErrorCode; reason: SsoFailureReason } {
  // The IdP answered the redirect with an error (the person cancelled at the
  // account chooser, or the request was refused): start again.
  if (error instanceof oidc.AuthorizationResponseError) {
    return { code: "sso_state", reason: "idp_error" };
  }
  // The token endpoint refused the code: already used, expired, or the PKCE
  // verifier does not match it.
  if (error instanceof oidc.ResponseBodyError)
    return { code: "sso_state", reason: "code_rejected" };
  if (error instanceof oidc.ClientError) {
    if (error.code === "OAUTH_TIMEOUT" || error.code === "OAUTH_ABORT" || !error.code) {
      return { code: "sso_unavailable", reason: "idp_unreachable" };
    }
    // A claim, timestamp or signature check failed: wrong aud/iss/nonce,
    // expired, or not signed by the issuer. Whatever it was, it is not this
    // attempt's token.
    return { code: "sso_state", reason: "token_invalid" };
  }
  return { code: "sso_unavailable", reason: "idp_unreachable" };
}

/**
 * Finish the flow: check the callback against the attempt cookie, redeem the
 * code, validate the ID token and return its claims — or a failure code.
 *
 * Never throws for anything a browser can cause; the caller redirects.
 */
export async function completeGoogleSignIn(
  params: URLSearchParams,
  cookie: string | undefined,
): Promise<SsoOutcome> {
  const pending = readPendingSso(cookie);
  if (!pending) return { ok: false, code: "sso_state", reason: "state_missing", pending: null };
  if (params.get("state") !== pending.state) {
    return { ok: false, code: "sso_state", reason: "state_mismatch", pending };
  }
  const client = googleOidcClient();
  if (!client) return { ok: false, code: "sso_unavailable", reason: "idp_unreachable", pending };

  // openid-client derives the token request's redirect_uri from the URL it is
  // handed, so hand it the REGISTERED one with the callback's parameters —
  // never `request.url`, which behind the edge is the pod's own address.
  const callbackUrl = new URL(client.redirectUri);
  for (const [name, value] of params) callbackUrl.searchParams.append(name, value);

  let claims: oidc.IDToken | undefined;
  try {
    const config = await configuration(client);
    const tokens = await oidc.authorizationCodeGrant(config, callbackUrl, {
      pkceCodeVerifier: pending.verifier,
      expectedState: pending.state,
      expectedNonce: pending.nonce,
      idTokenExpected: true,
    });
    claims = tokens.claims();
  } catch (error) {
    return { ok: false, ...classify(error), pending };
  }

  if (!claims || typeof claims.sub !== "string" || typeof claims.email !== "string") {
    return { ok: false, code: "sso_state", reason: "claims_missing", pending };
  }
  // Strictly `true`: Google sends a boolean, and a string "true" from anything
  // else is not a verification we recognise.
  if (claims.email_verified !== true) {
    return { ok: false, code: "sso_unverified", reason: "email_unverified", pending };
  }
  return {
    ok: true,
    pending,
    claims: {
      sub: claims.sub,
      email: claims.email.trim().toLowerCase(),
      hd: typeof claims.hd === "string" && claims.hd ? claims.hd.toLowerCase() : null,
      name: typeof claims.name === "string" && claims.name.trim() ? claims.name.trim() : null,
      emailVerified: claims.email_verified,
    },
  };
}
