import "server-only";
import type { IDToken } from "openid-client";

/**
 * The sign-in provider registry (#1843, epic #1842): every way into the
 * product other than a password is an OpenID Connect issuer described by ONE
 * entry below. Google is the first; Microsoft (#1844) and Salesforce (#1845)
 * are each an entry plus their environment, and nothing else:
 *
 * - `/api/auth/sso/[provider]/{start,callback}` serve every entry, and answer
 *   404 for an id that is not here or not switched on;
 * - the login cards and the invite page draw one "Continue with <label>" per
 *   enabled entry;
 * - the first-sign-in router (`first-signin.ts`) and everything after it work
 *   on `ProviderClaims`, the provider-neutral shape an entry's mapper
 *   produces — never on a provider's own token.
 *
 * The protocol is the same for all of them (`oidc-sso.ts`: discovery, PKCE,
 * state, nonce, a JWKS-verified ID token). What differs per provider is only
 * what is described here. No entry is a broker: an identity broker would be
 * one more issuer.
 */

/** A verified sign-in, in the shape every provider's ID token becomes. */
export interface ProviderClaims {
  /** The registry id. Also `erweb.identities.provider`. Set by the protocol
   * layer from the route's entry, never by a mapper, so an entry cannot
   * claim to be another provider. */
  readonly provider: string;
  /** The provider's stable account id (OIDC `sub`) — the only thing an
   * identity is keyed on, together with `provider`. */
  readonly subject: string;
  /** Lowercased and trimmed. Proves nothing unless `emailVerified`: every
   * step that matches on it or writes it as an account's address is gated on
   * that (#1843). */
  readonly email: string;
  /** Strictly what the provider asserted, and false when it asserted nothing. */
  readonly emailVerified: boolean;
  readonly name: string | null;
  /** Google's hosted (Workspace) domain; null for a consumer account and for
   * every other provider. Only the staff rule reads it, and only from Google. */
  readonly hd: string | null;
}

/** What an entry's mapper returns: everything but the provider, which the
 * protocol layer adds from the entry itself. */
export type MappedClaims = Omit<ProviderClaims, "provider">;

/** The environment variables an entry reads. Never `NEXT_PUBLIC_*`. */
export interface OidcEnvNames {
  readonly clientId: string;
  readonly clientSecret: string;
  /** Overrides the entry's issuer. Honoured only as https, or plain http on a
   * loopback host — the mock IdP — so it cannot point a deployment at a
   * plaintext issuer. */
  readonly issuer: string;
  /** The provider's switch: on only for "1" or "true". A configured client
   * with the switch off is off; a switch with no client is off too. */
  readonly enabled: string;
}

/**
 * The house names for a provider's variables. Google's are exactly the names
 * it always had (`ERWEB_OIDC_GOOGLE_CLIENT_ID`, `…_CLIENT_SECRET`, `…_ISSUER`,
 * `ERWEB_GOOGLE_SSO_ENABLED`), so the pattern was chosen to keep them.
 */
export function oidcEnvNames(id: string): OidcEnvNames {
  const upper = id.toUpperCase();
  return {
    clientId: `ERWEB_OIDC_${upper}_CLIENT_ID`,
    clientSecret: `ERWEB_OIDC_${upper}_CLIENT_SECRET`,
    issuer: `ERWEB_OIDC_${upper}_ISSUER`,
    enabled: `ERWEB_${upper}_SSO_ENABLED`,
  };
}

export interface SsoProvider {
  /** Lowercase letters and digits: a URL segment, a cookie-name suffix, an
   * env-name infix and the `identities.provider` value, all at once. */
  readonly id: string;
  /** "Continue with <label>". */
  readonly label: string;
  /** Discovery is `<issuer>/.well-known/openid-configuration`. */
  readonly issuer: string;
  readonly env: OidcEnvNames;
  readonly scope: string;
  /** Extra authorization-request parameters. The protocol's own (state,
   * nonce, PKCE, redirect_uri, scope, …) cannot be overridden from here. */
  readonly authorizationParams: Readonly<Record<string, string>>;
  /**
   * Refuse the whole sign-in when the email is not verified — returning
   * users and links included — rather than only the email-based routing.
   * Google sets it: it always sends `email_verified`, and its sign-in has
   * always refused an unverified address outright.
   */
  readonly requireVerifiedEmail: boolean;
  /** The ID token's claims → the neutral shape, or null when the token lacks
   * what an identity needs (a subject and an email). */
  readonly mapClaims: (token: IDToken) => MappedClaims | null;
  /**
   * The issuer check, run on the ID token AFTER openid-client's own `iss`
   * check against the discovered metadata. Most providers use the exact
   * match (`exactIssuer`). A multi-tenant issuer whose discovery document
   * carries a template (Microsoft's `…/{tenantid}/v2.0`) supplies its own here
   * — for instance to pin `tid`, or to restrict which tenants may sign in.
   */
  readonly validateIssuer: (token: IDToken, discoveredIssuer: string) => boolean;
}

/** The default issuer check: the token's `iss` is the issuer discovered, exactly. */
export function exactIssuer(token: IDToken, discoveredIssuer: string): boolean {
  return token.iss === discoveredIssuer;
}

function trimmedOrNull(value: unknown): string | null {
  return typeof value === "string" && value.trim() ? value.trim() : null;
}

/** Sign in with Google (#1399): Google's own issuer, its `hd` claim, and an
 * account chooser on every attempt. */
const google: SsoProvider = {
  id: "google",
  label: "Google",
  issuer: "https://accounts.google.com",
  env: oidcEnvNames("google"),
  scope: "openid email profile",
  // Always show the account chooser: someone signed into several Google
  // accounts must pick deliberately, and "link" must never silently reuse
  // whichever account the browser happened to be on.
  authorizationParams: { prompt: "select_account" },
  requireVerifiedEmail: true,
  mapClaims: (token) => {
    if (typeof token.sub !== "string" || typeof token.email !== "string") return null;
    return {
      subject: token.sub,
      email: token.email.trim().toLowerCase(),
      // Strictly `true`: Google sends a boolean, and a string "true" from
      // anything else is not a verification we recognise.
      emailVerified: token.email_verified === true,
      name: trimmedOrNull(token.name),
      hd: typeof token.hd === "string" && token.hd ? token.hd.toLowerCase() : null,
    };
  },
  validateIssuer: exactIssuer,
};

/** Every provider the product knows. Order is the order of the buttons. */
export const SSO_PROVIDERS: readonly SsoProvider[] = [google];
