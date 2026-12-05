import "server-only";

import { env, type Env } from "@/lib/env";

/**
 * Google sign-in's OAuth client, read from the environment (#1397).
 *
 * The one place that decides whether Google sign-in is *configured*. Whether it
 * is *enabled* is a separate switch (`ERWEB_GOOGLE_SSO_ENABLED`, #1399): a flag
 * can turn a configured client off, but nothing can turn an unconfigured one on.
 *
 * Three values, all required, and a missing or empty one means "not configured"
 * rather than an error — the variables are optional precisely so a deploy
 * without them boots with Google sign-in off (the zod schema in `src/lib/env.ts`
 * says the same). `ERWEB_PUBLIC_BASE_URL` is the third, and the reason it is
 * required is the security property of the whole flow:
 *
 * **The redirect URI is configuration, never derived from the request.** Google
 * compares it byte for byte against the URIs registered on the client, and a
 * Host header is attacker-supplied. Building it from the deployment's own
 * origin means a request carrying a forged Host cannot steer where Google sends
 * the authorization code; on a deployment with no known origin (a dev namespace
 * without an Ingress) Google sign-in is simply off.
 */

/** Where Google returns the browser. Registered on the client verbatim. */
export const GOOGLE_CALLBACK_PATH = "/api/auth/sso/google/callback";

export interface GoogleOidcClient {
  readonly clientId: string;
  readonly clientSecret: string;
  /** `<ERWEB_PUBLIC_BASE_URL>/api/auth/sso/google/callback`, exactly. */
  readonly redirectUri: string;
}

type GoogleEnv = Pick<
  Env,
  "ERWEB_OIDC_GOOGLE_CLIENT_ID" | "ERWEB_OIDC_GOOGLE_CLIENT_SECRET" | "ERWEB_PUBLIC_BASE_URL"
>;

/**
 * The redirect URI for an origin, or null when the origin cannot carry one.
 *
 * Google accepts plain `http` only for loopback hosts, so anything else must be
 * `https`. An origin with a path, query or credentials is a misconfiguration,
 * not something to silently trim: the registered URI would not match it.
 */
export function googleRedirectUri(origin: string | undefined): string | null {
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
  return `${url.origin}${GOOGLE_CALLBACK_PATH}`;
}

/** The configured client, or null when Google sign-in cannot run here. */
export function googleOidcClient(source: GoogleEnv = env()): GoogleOidcClient | null {
  const clientId = source.ERWEB_OIDC_GOOGLE_CLIENT_ID?.trim();
  const clientSecret = source.ERWEB_OIDC_GOOGLE_CLIENT_SECRET?.trim();
  const redirectUri = googleRedirectUri(source.ERWEB_PUBLIC_BASE_URL?.trim());
  if (!clientId || !clientSecret || !redirectUri) return null;
  return { clientId, clientSecret, redirectUri };
}
