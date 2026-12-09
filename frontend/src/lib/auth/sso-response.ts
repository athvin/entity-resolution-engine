import "server-only";
import { NextResponse } from "next/server";

import type { OidcClient } from "./sso-config";
import type { SsoProvider } from "./sso-providers";

/** The attempt's cookie path: the SSO routes only. */
export const SSO_COOKIE_PATH = "/api/auth/sso";
export const SSO_COOKIE_MAX_AGE = 10 * 60;

/** One attempt cookie per provider and browser: `er_sso_google` for Google. */
export function attemptCookieName(provider: Pick<SsoProvider, "id">): string {
  return `er_sso_${provider.id}`;
}

/**
 * Response helpers for the two SSO routes (#1399, #1843).
 *
 * Redirects back into the app use a RELATIVE `Location`. The route runs behind
 * the edge, where `request.url` is the pod's own address, so an absolute URL
 * built from it would send the browser to `http://localhost:3000`; a relative
 * one resolves against the address the browser actually used, and cannot
 * point off-site by construction.
 */
export function redirectWithinApp(path: string): NextResponse {
  if (!path.startsWith("/") || path.startsWith("//")) {
    throw new Error("redirectWithinApp takes a same-origin path");
  }
  return new NextResponse(null, { status: 303, headers: { location: path } });
}

/** 404 for an unknown or switched-off provider: its routes do not exist. */
export function notFound(): NextResponse {
  return NextResponse.json({ detail: "not found" }, { status: 404 });
}

/** The origin `next` must resolve to, for `safeNextPath`: the configured one. */
export function appOrigin(client: OidcClient | null): string {
  return client ? new URL(client.redirectUri).origin : "http://localhost";
}

function attemptCookieOptions(maxAge: number) {
  return {
    httpOnly: true as const,
    // Lax, not Strict: the callback is a top-level navigation FROM the
    // provider, and Strict would withhold the cookie on exactly that request.
    sameSite: "lax" as const,
    secure: process.env.ERWEB_INSECURE_COOKIES !== "1",
    path: SSO_COOKIE_PATH,
    maxAge,
  };
}

export function setAttemptCookie(
  response: NextResponse,
  provider: Pick<SsoProvider, "id">,
  value: string,
): void {
  response.cookies.set(
    attemptCookieName(provider),
    value,
    attemptCookieOptions(SSO_COOKIE_MAX_AGE),
  );
}

/** Single use: every callback response deletes the attempt, success or not. */
export function clearAttemptCookie(
  response: NextResponse,
  provider: Pick<SsoProvider, "id">,
): void {
  response.cookies.set(attemptCookieName(provider), "", attemptCookieOptions(0));
}
