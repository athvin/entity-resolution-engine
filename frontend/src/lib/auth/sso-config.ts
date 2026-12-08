import "server-only";

import type { SsoChoice } from "@/lib/domain/sso";
import { env, flagOn } from "@/lib/env";
import { SSO_PROVIDERS, type SsoProvider } from "./sso-providers";

/**
 * Whether a sign-in provider is configured and switched on, read from the
 * environment by the names its registry entry gives (#1397, #1399, #1843).
 *
 * The one place that decides it. A configured client needs three values —
 * the client id, the client secret and `ERWEB_PUBLIC_BASE_URL` — and a missing
 * or empty one means "not configured" rather than an error, so a deploy without
 * them boots with that provider off. The switch is separate: a flag can turn a
 * configured client off, but nothing can turn an unconfigured one on.
 *
 * **The redirect URI is configuration, never derived from the request.** A
 * provider compares it byte for byte against the URIs registered on the
 * client, and a Host header is attacker-supplied. Building it from the
 * deployment's own origin means a forged Host cannot steer where the
 * authorization code is sent; on a deployment with no known origin (a dev
 * namespace without an Ingress) every provider is simply off.
 *
 * For Google that URI is `<origin>/api/auth/sso/google/callback`, exactly as
 * it was before the registry: the path is `/api/auth/sso/<id>/callback`.
 */

type Source = Readonly<Record<string, string | undefined>>;

export interface OidcClient {
  readonly clientId: string;
  readonly clientSecret: string;
  /** `<ERWEB_PUBLIC_BASE_URL>/api/auth/sso/<id>/callback`, exactly. */
  readonly redirectUri: string;
}

/** Where a provider returns the browser. Registered on its client verbatim. */
export function ssoCallbackPath(provider: Pick<SsoProvider, "id">): string {
  return `/api/auth/sso/${provider.id}/callback`;
}

/**
 * The redirect URI for an origin, or null when the origin cannot carry one.
 *
 * Providers accept plain `http` only for loopback hosts, so anything else must
 * be `https`. An origin with a path, query or credentials is a
 * misconfiguration, not something to silently trim: the registered URI would
 * not match it.
 */
export function ssoRedirectUri(
  provider: Pick<SsoProvider, "id">,
  origin: string | undefined,
): string | null {
  if (!origin) return null;
  let url: URL;
  try {
    url = new URL(origin);
  } catch {
    return null;
  }
  const loopback = url.hostname === "localhost" || url.hostname === "127.0.0.1";
  const schemeOk = url.protocol === "https:" || (url.protocol === "http:" && loopback);
  const bareOrigin = url.pathname === "/" && !url.search && !url.hash && !url.username;
  if (!schemeOk || !bareOrigin) return null;
  return `${url.origin}${ssoCallbackPath(provider)}`;
}

/** The provider's configured client, or null when it cannot run here. */
export function ssoClient(
  provider: Pick<SsoProvider, "id" | "env">,
  source: Source = process.env,
): OidcClient | null {
  const clientId = source[provider.env.clientId]?.trim();
  const clientSecret = source[provider.env.clientSecret]?.trim();
  const redirectUri = ssoRedirectUri(provider, source.ERWEB_PUBLIC_BASE_URL?.trim());
  if (!clientId || !clientSecret || !redirectUri) return null;
  return { clientId, clientSecret, redirectUri };
}

/**
 * The issuer to discover: the entry's own, unless its `…_ISSUER` variable
 * names another. The override is honoured only as https, or plain http on a
 * loopback host — the mock IdP — so it cannot quietly point a deployment at a
 * plaintext issuer.
 */
export function ssoIssuer(
  provider: Pick<SsoProvider, "issuer">,
  override: string | undefined,
): URL | null {
  if (!override) return new URL(provider.issuer);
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

/** The registry entry for an id, or null. An exact match: no prototype keys,
 * no case folding — the id is a URL segment someone can type. */
export function ssoProvider(id: string): SsoProvider | null {
  return SSO_PROVIDERS.find((provider) => provider.id === id) ?? null;
}

function enabled(provider: SsoProvider, source: Source): boolean {
  try {
    // An environment that does not parse is not one to start an OAuth flow
    // in; the first real request reports the parse error itself.
    env();
  } catch {
    return false;
  }
  return flagOn(source[provider.env.enabled]) && ssoClient(provider, source) !== null;
}

/** A provider is offered only when switched on AND fully configured. */
export function ssoEnabled(id: string, source: Source = process.env): boolean {
  const provider = ssoProvider(id);
  return provider !== null && enabled(provider, source);
}

/** The entry for a route's `[provider]` segment, or null — unknown and
 * switched-off ids are the same 404. */
export function enabledSsoProvider(id: string, source: Source = process.env): SsoProvider | null {
  const provider = ssoProvider(id);
  return provider && enabled(provider, source) ? provider : null;
}

/** Every provider on offer, in registry order: one button each. */
export function enabledSsoChoices(source: Source = process.env): SsoChoice[] {
  return SSO_PROVIDERS.filter((provider) => enabled(provider, source)).map(({ id, label }) => ({
    id,
    label,
  }));
}
