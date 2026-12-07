import "server-only";
import { NextResponse } from "next/server";

import { googleOidcClient } from "./google-config";
import { SSO_COOKIE, SSO_COOKIE_MAX_AGE, SSO_COOKIE_PATH } from "./google-sso";

/**
 * Response helpers for the two SSO routes (#1399).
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

/** 404 for everything when the feature is off: the routes do not exist. */
export function notFound(): NextResponse {
  return NextResponse.json({ detail: "not found" }, { status: 404 });
}

/** The origin `next` must resolve to, for `safeNextPath`. */
export function appOrigin(): string {
  const client = googleOidcClient();
  return client ? new URL(client.redirectUri).origin : "http://localhost";
}

function attemptCookieOptions(maxAge: number) {
  return {
    httpOnly: true as const,
    // Lax, not Strict: the callback is a top-level navigation FROM Google, and
    // Strict would withhold the cookie on exactly that request.
    sameSite: "lax" as const,
    secure: process.env.ERWEB_INSECURE_COOKIES !== "1",
    path: SSO_COOKIE_PATH,
    maxAge,
  };
}

export function setAttemptCookie(response: NextResponse, value: string): void {
  response.cookies.set(SSO_COOKIE, value, attemptCookieOptions(SSO_COOKIE_MAX_AGE));
}

/** Single use: every callback response deletes the attempt, success or not. */
export function clearAttemptCookie(response: NextResponse): void {
  response.cookies.set(SSO_COOKIE, "", attemptCookieOptions(0));
}
