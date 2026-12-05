import type { NextRequest, NextResponse } from "next/server";

import { completeGoogleSignIn, googleSsoEnabled, SSO_COOKIE } from "@/lib/auth/google-sso";
import { linkGoogle, noFirstSignIn, signInWithGoogle } from "@/lib/auth/google-signin";
import { SESSION_COOKIE, identityFromCookies, sessionCookieOptions } from "@/lib/auth/session";
import {
  appOrigin,
  clearAttemptCookie,
  notFound,
  redirectWithinApp,
} from "@/lib/auth/sso-response";
import { writeAnonymousAudit } from "@/lib/bff/audit";

/**
 * `GET /api/auth/sso/google/callback` — Google sends the browser back here
 * (#1399). Registered on the OAuth client verbatim; see google-config.ts.
 *
 * The attempt cookie is deleted on EVERY response from here, before anything
 * else can go wrong, so a callback URL replayed later finds no attempt and
 * fails with `sso_state` — the code is single-use at Google too, but the
 * cookie makes it single-use here without relying on that.
 *
 * Every outcome is a redirect: to where the person was going, to Settings
 * after a link, or to `/login?error=<code>` with one sentence of copy.
 */
export async function GET(request: NextRequest): Promise<NextResponse> {
  if (!googleSsoEnabled()) return notFound();
  const outcome = await completeGoogleSignIn(
    request.nextUrl.searchParams,
    request.cookies.get(SSO_COOKIE)?.value,
  );
  const origin = appOrigin();

  let target: string;
  let sessionToken: string | undefined;
  if (!outcome.ok) {
    await writeAnonymousAudit(
      "auth.sso.failed",
      { provider: "google", reason: outcome.reason },
      outcome.pending?.linkUserId ?? null,
    );
    target = `/login?error=${outcome.code}`;
  } else if (outcome.pending.intent === "link") {
    ({ target } = await linkGoogle(
      outcome.claims,
      outcome.pending,
      await identityFromCookies(),
      origin,
    ));
  } else {
    ({ target, sessionToken } = await signInWithGoogle(
      outcome.claims,
      outcome.pending,
      origin,
      noFirstSignIn,
    ));
  }

  const response = redirectWithinApp(target);
  clearAttemptCookie(response);
  if (sessionToken) response.cookies.set(SESSION_COOKIE, sessionToken, sessionCookieOptions());
  return response;
}
