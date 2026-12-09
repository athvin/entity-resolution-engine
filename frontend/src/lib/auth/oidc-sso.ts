import "server-only";
import * as oidc from "openid-client";
import { z } from "zod";

import { ssoClient, ssoIssuer, type OidcClient } from "./sso-config";
import type { ProviderClaims, SsoProvider } from "./sso-providers";
import { seal, unseal } from "./sealed-cookie";

/**
 * Sign in with a registry provider: the OIDC authorization-code flow with
 * PKCE, run directly in the BFF with `openid-client` v6 (#1399, #1843,
 * frontend-design §2.4). The same protocol for every provider; what differs is
 * the entry in `sso-providers.ts`.
 *
 * This module owns the protocol and nothing else. It never decides who a
 * person is to the product — the callback route does that with what this
 * returns, and an unknown account goes to the first-sign-in router (#1400)
 * rather than being matched to anyone here.
 *
 * What it checks, all of it before a claim is believed:
 *
 * - **the provider** — the attempt cookie is named for the provider and sealed
 *   for it (`sso-<id>` is the seal's purpose and its additional data), so an
 *   attempt begun with one provider cannot be completed at another's callback.
 * - **state** — the value sent to the provider comes back unchanged (CSRF on
 *   the callback). Held in a sealed cookie, never in a query parameter we wrote.
 * - **PKCE** — the code is only redeemable with the verifier, which never left
 *   this server unencrypted, so a code intercepted in the redirect is useless.
 * - **nonce** — the ID token was minted for THIS attempt (replay).
 * - **the ID token** — `iss` is the issuer discovered, `aud` our client id,
 *   `exp`/`iat` current; and its signature against the issuer's JWKS
 *   (`enableNonRepudiationChecks`), which OIDC Core makes optional over TLS
 *   and this flow does anyway. Then the entry's own issuer hook.
 * - **email_verified** — where the entry requires it (Google), an unverified
 *   address refuses the whole sign-in. Elsewhere it travels as
 *   `emailVerified`, and nothing email-based runs on a false one.
 */

/** The attempt's cookie path: the SSO routes only. */
export const SSO_COOKIE_PATH = "/api/auth/sso";
export const SSO_COOKIE_MAX_AGE = 10 * 60;

/** One attempt cookie per provider and browser: `er_sso_google` for Google. */
export function attemptCookieName(provider: Pick<SsoProvider, "id">): string {
  return `er_sso_${provider.id}`;
}

/** The seal's purpose, which binds the attempt to its provider. */
function attemptPurpose(provider: Pick<SsoProvider, "id">): string {
  return `sso-${provider.id}`;
}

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

export type SignInIntent = Pick<PendingSso, "intent" | "next" | "invite" | "linkUserId">;

export type SsoOutcome =
  | { ok: true; claims: ProviderClaims; pending: SignInIntent }
  | { ok: false; code: SsoErrorCode; reason: SsoFailureReason; pending: SignInIntent | null };

// Discovery is cached per process and provider, keyed on what it was
// discovered for, and dropped on failure so an outage at boot is not
// remembered forever. Stashed on globalThis for the reason src/lib/db/index.ts
// gives: Next keeps separate module graphs, and two caches would mean two
// discoveries.
const stash = globalThis as {
  __erSsoOidc?: Map<string, { key: string; config: Promise<oidc.Configuration> }>;
};

function configuration(provider: SsoProvider, client: OidcClient): Promise<oidc.Configuration> {
  const issuer = ssoIssuer(provider, process.env[provider.env.issuer]);
  if (!issuer) return Promise.reject(new Error(`${provider.env.issuer} is not usable`));
  const cache = (stash.__erSsoOidc ??= new Map());
  const key = `${issuer.href}|${client.clientId}`;
  const cached = cache.get(provider.id);
  if (cached?.key === key) return cached.config;
  const execute: ((config: oidc.Configuration) => void)[] = [oidc.enableNonRepudiationChecks];
  // Plain http is reachable only through ssoIssuer's loopback rule — the mock
  // IdP in the test tiers. openid-client marks this function deprecated "only
  // to make it stand out", which is the point: this is the one place it is
  // used, and nothing outside a loopback issuer can reach it.
  if (issuer.protocol === "http:") {
    // eslint-disable-next-line @typescript-eslint/no-deprecated -- loopback test IdP only; see above
    execute.push(oidc.allowInsecureRequests);
  }
  const config = oidc.discovery(issuer, client.clientId, client.clientSecret, undefined, {
    execute,
    timeout: 10,
  });
  cache.set(provider.id, { key, config });
  config.catch(() => {
    if (cache.get(provider.id)?.config === config) cache.delete(provider.id);
  });
  return config;
}

/** Authorization parameters the protocol owns; an entry cannot set them. */
const RESERVED_PARAMS = new Set([
  "client_id",
  "redirect_uri",
  "response_type",
  "scope",
  "state",
  "nonce",
  "code_challenge",
  "code_challenge_method",
]);

/** The redirect to the provider, and the sealed attempt cookie that goes with it. */
export async function beginSignIn(
  provider: SsoProvider,
  options: {
    next: string | null;
    invite: string | null;
    intent: "login" | "link";
    linkUserId: string | null;
  },
): Promise<{ url: URL; cookie: string }> {
  const client = ssoClient(provider);
  if (!client) throw new Error(`${provider.label} sign-in is not configured`);
  const config = await configuration(provider, client);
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
  const extra = Object.fromEntries(
    Object.entries(provider.authorizationParams).filter(([name]) => !RESERVED_PARAMS.has(name)),
  );
  const url = oidc.buildAuthorizationUrl(config, {
    redirect_uri: client.redirectUri,
    scope: provider.scope,
    ...extra,
    state: pending.state,
    nonce: pending.nonce,
    code_challenge: await oidc.calculatePKCECodeChallenge(verifier),
    code_challenge_method: "S256",
  });
  return { url, cookie: seal(attemptPurpose(provider), pending, SSO_COOKIE_MAX_AGE) };
}

/** Read a provider's attempt cookie back; null when absent, forged, expired,
 * or sealed for another provider. */
export function readPendingSso(
  provider: Pick<SsoProvider, "id">,
  cookie: string | undefined,
): PendingSso | null {
  return unseal(attemptPurpose(provider), cookie, pendingShape);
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
 * Finish the flow: check the callback against the provider's attempt cookie,
 * redeem the code, validate the ID token and return its neutral claims — or a
 * failure code.
 *
 * Never throws for anything a browser can cause; the caller redirects.
 */
export async function completeSignIn(
  provider: SsoProvider,
  params: URLSearchParams,
  cookie: string | undefined,
): Promise<SsoOutcome> {
  const pending = readPendingSso(provider, cookie);
  if (!pending) return { ok: false, code: "sso_state", reason: "state_missing", pending: null };
  if (params.get("state") !== pending.state) {
    return { ok: false, code: "sso_state", reason: "state_mismatch", pending };
  }
  const client = ssoClient(provider);
  if (!client) return { ok: false, code: "sso_unavailable", reason: "idp_unreachable", pending };

  // openid-client derives the token request's redirect_uri from the URL it is
  // handed, so hand it the REGISTERED one with the callback's parameters —
  // never `request.url`, which behind the edge is the pod's own address.
  const callbackUrl = new URL(client.redirectUri);
  for (const [name, value] of params) callbackUrl.searchParams.append(name, value);

  let token: oidc.IDToken | undefined;
  let discoveredIssuer: string;
  try {
    const config = await configuration(provider, client);
    const tokens = await oidc.authorizationCodeGrant(config, callbackUrl, {
      pkceCodeVerifier: pending.verifier,
      expectedState: pending.state,
      expectedNonce: pending.nonce,
      idTokenExpected: true,
    });
    token = tokens.claims();
    discoveredIssuer = config.serverMetadata().issuer;
  } catch (error) {
    return { ok: false, ...classify(error), pending };
  }

  if (!token) return { ok: false, code: "sso_state", reason: "claims_missing", pending };
  if (!provider.validateIssuer(token, discoveredIssuer)) {
    return { ok: false, code: "sso_state", reason: "token_invalid", pending };
  }
  const mapped = provider.mapClaims(token);
  if (!mapped?.subject || !mapped.email) {
    return { ok: false, code: "sso_state", reason: "claims_missing", pending };
  }
  if (provider.requireVerifiedEmail && !mapped.emailVerified) {
    return { ok: false, code: "sso_unverified", reason: "email_unverified", pending };
  }
  // The provider comes from the entry the route resolved, never from the
  // mapper: an entry cannot speak for another provider (the staff rule is
  // Google's alone).
  return { ok: true, pending, claims: { ...mapped, provider: provider.id } };
}
