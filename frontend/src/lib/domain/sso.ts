/**
 * The browser's view of the sign-in provider registry (#1843): which
 * providers to draw a button for, and where each button goes. Everything else
 * about a provider — its client, its issuer, its claim mapping — stays in the
 * server-only registry (`src/lib/auth/sso-providers.ts`); a server component
 * hands its client components this much and no more.
 */

/** One "Continue with <label>" button. */
export interface SsoChoice {
  readonly id: string;
  readonly label: string;
}

/**
 * A provider's start route, carrying `next`, `invite` or `intent` through.
 * The route sanitizes every one of them; this only builds the link.
 */
export function ssoStartHref(
  provider: string,
  query: Readonly<Record<string, string | null | undefined>> = {},
): string {
  // encodeURIComponent rather than URLSearchParams, which writes a space as
  // `+` and escapes `!'()`: the links stay byte-identical to the ones the
  // Google-only pages built.
  const search = Object.entries(query)
    .filter((entry): entry is [string, string] => Boolean(entry[1]))
    .map(([name, value]) => `${name}=${encodeURIComponent(value)}`)
    .join("&");
  return `/api/auth/sso/${encodeURIComponent(provider)}/start${search ? `?${search}` : ""}`;
}

/**
 * The provider named in sign-in copy: its label when exactly one is offered,
 * otherwise null, and the copy is written without one. With Google alone the
 * words are what they were before there was a registry.
 */
export function soleProviderLabel(choices: readonly SsoChoice[]): string | null {
  return choices.length === 1 ? (choices[0]?.label ?? null) : null;
}
