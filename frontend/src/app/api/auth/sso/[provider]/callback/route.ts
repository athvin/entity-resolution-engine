import type { NextRequest, NextResponse } from "next/server";

import { PENDING_IDENTITY_COOKIE, pendingIdentityCookieOptions } from "@/lib/auth/pending-identity";
import { SESSION_COOKIE, sessionCookieOptions } from "@/lib/auth/session";
import {
  attemptCookieName,
  clearAttemptCookie,
  notFound,
  redirectWithinApp,
} from "@/lib/auth/sso-response";
import { finishWithRust, usesFixtureProvider } from "@/lib/bff/sso";

/** Apply the account service's redirect and cookies at the existing registered URL. */
export async function GET(
  request: NextRequest,
  { params }: { params: Promise<{ provider: string }> },
): Promise<NextResponse> {
  const id = (await params).provider;
  if (!/^[a-z0-9]+$/.test(id)) return notFound();
  const provider = { id };
  const cookie = request.cookies.get(attemptCookieName(provider))?.value;
  const result = usesFixtureProvider()
    ? await (
        await import("@/lib/db/pglite-sso")
      ).finishFixture(id, request.nextUrl.searchParams, cookie)
    : await finishWithRust(provider, request.nextUrl.searchParams, cookie);
  if (!result) return notFound();
  const { target, sessionToken, sessionMaxAgeSeconds, pendingIdentity } = result;
  const response = redirectWithinApp(target);
  clearAttemptCookie(response, provider);
  if (sessionToken) {
    response.cookies.set(SESSION_COOKIE, sessionToken, sessionCookieOptions(sessionMaxAgeSeconds));
  }
  // Always replaced: a held identity from an earlier attempt must not outlive
  // this one and be read by /join or /welcome as if it were the new account.
  response.cookies.set(
    PENDING_IDENTITY_COOKIE,
    pendingIdentity ?? "",
    pendingIdentityCookieOptions(pendingIdentity ? undefined : 0),
  );
  return response;
}
