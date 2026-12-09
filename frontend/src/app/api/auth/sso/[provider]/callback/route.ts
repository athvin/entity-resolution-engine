import { usesFixtureProvider, verifyWithRust } from "@/lib/bff/sso";
import { env } from "@/lib/env";
import type { NextRequest, NextResponse } from "next/server";

import { firstSignIn } from "@/lib/auth/first-signin";
import { attemptCookieName, completeSignIn } from "@/lib/auth/oidc-sso";
import { PENDING_IDENTITY_COOKIE, pendingIdentityCookieOptions } from "@/lib/auth/pending-identity";
import { SESSION_COOKIE, identityFromCookies, sessionCookieOptions } from "@/lib/auth/session";
import { enabledSsoProvider, ssoClient, ssoProvider } from "@/lib/auth/sso-config";
import {
  appOrigin,
  clearAttemptCookie,
  notFound,
  redirectWithinApp,
} from "@/lib/auth/sso-response";
import { linkProvider, signInWithProvider } from "@/lib/auth/sso-signin";
import { writeAnonymousAudit } from "@/lib/bff/audit";

/**
 * `GET /api/auth/sso/[provider]/callback` — a registry provider sends the
 * browser back here (#1399, #1843). Registered on each provider's OAuth client
 * verbatim; Google's is `/api/auth/sso/google/callback`, the path it always
 * had. See sso-config.ts.
 *
 * The attempt read is the one cookie named AND sealed for this provider, so an
 * attempt begun at another provider finds nothing here and fails `sso_state`.
 * It is deleted on EVERY response from here, before anything else can go
 * wrong, so a callback URL replayed later finds no attempt and fails the same
 * way — the code is single-use at the provider too, but the cookie makes it
 * single-use here without relying on that.
 *
 * Every outcome is a redirect: to where the person was going, to Settings
 * after a link, or to `/login?error=<code>` with one sentence of copy.
 */
export async function GET(
  request: NextRequest,
  { params }: { params: Promise<{ provider: string }> },
): Promise<NextResponse> {
  const id = (await params).provider;
  const fixture = usesFixtureProvider();
  const provider = fixture ? enabledSsoProvider(id) : ssoProvider(id);
  if (!provider) return notFound();
  const cookie = request.cookies.get(attemptCookieName(provider))?.value;
  const outcome = fixture
    ? await completeSignIn(provider, request.nextUrl.searchParams, cookie)
    : await verifyWithRust(provider, request.nextUrl.searchParams, cookie);
  if (!outcome) return notFound();
  const origin = fixture
    ? appOrigin(ssoClient(provider))
    : (env().ERWEB_PUBLIC_BASE_URL ?? "http://localhost");

  let target: string;
  let sessionToken: string | undefined;
  let sessionMaxAgeSeconds: number | undefined;
  let pendingIdentity: string | undefined;
  if (!outcome.ok) {
    await writeAnonymousAudit(
      "auth.sso.failed",
      { provider: provider.id, reason: outcome.reason },
      outcome.pending?.linkUserId ?? null,
    );
    target = `/login?error=${outcome.code}`;
  } else if (outcome.pending.intent === "link") {
    ({ target } = await linkProvider(
      outcome.claims,
      outcome.pending,
      await identityFromCookies(),
      origin,
    ));
  } else {
    ({ target, sessionToken, sessionMaxAgeSeconds, pendingIdentity } = await signInWithProvider(
      outcome.claims,
      outcome.pending,
      origin,
      firstSignIn,
    ));
  }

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
