import { startWithRust, usesFixtureProvider } from "@/lib/bff/sso";
import { NextResponse, type NextRequest } from "next/server";

import { beginSignIn } from "@/lib/auth/oidc-sso";
import { safeNextPath } from "@/lib/auth/redirect";
import { identityFromCookies } from "@/lib/auth/session";
import { enabledSsoProvider, ssoClient, ssoProvider } from "@/lib/auth/sso-config";
import { appOrigin, notFound, redirectWithinApp, setAttemptCookie } from "@/lib/auth/sso-response";

/**
 * `GET /api/auth/sso/[provider]/start` — send the browser to a registry
 * provider (#1399, #1843). `/api/auth/sso/google/start` is Google's.
 *
 * An id that is not in the registry, or whose provider is switched off or not
 * configured, is a 404: the route does not exist for it.
 *
 * A GET, not a form POST: the CSP's `form-action 'self'` would report a POST
 * that redirects off-site. Nothing here changes state on our side beyond the
 * attempt cookie, so a cross-site GET can at most start an attempt the victim
 * then has to complete at the provider's account chooser themselves.
 *
 * Query: `next` (a same-origin path, through `safeNextPath`), `invite` (an
 * invite token for #1400's router), `intent=link` (attach this provider's
 * account to the signed-in user — requires a session now, and again at the
 * callback).
 */

/** Invite tokens are 32 random bytes, base64url: 43 characters. */
const INVITE_TOKEN = /^[A-Za-z0-9_-]{20,128}$/;

export async function GET(
  request: NextRequest,
  { params }: { params: Promise<{ provider: string }> },
): Promise<NextResponse> {
  const id = (await params).provider;
  const fixture = usesFixtureProvider();
  const provider = fixture ? enabledSsoProvider(id) : ssoProvider(id);
  if (!provider) return notFound();
  const query = request.nextUrl.searchParams;
  if (!fixture) return startWithRust(provider, query);
  const intent = query.get("intent") === "link" ? "link" : "login";
  const next = safeNextPath(query.get("next"), appOrigin(ssoClient(provider)));
  const rawInvite = query.get("invite");
  const invite = rawInvite && INVITE_TOKEN.test(rawInvite) ? rawInvite : null;

  let linkUserId: string | null = null;
  if (intent === "link") {
    const identity = await identityFromCookies();
    if (!identity) return redirectWithinApp("/login");
    linkUserId = identity.user.id;
  }

  let begun: Awaited<ReturnType<typeof beginSignIn>>;
  try {
    begun = await beginSignIn(provider, { next, invite, intent, linkUserId });
  } catch {
    // Discovery failed: the provider (or the configured issuer) is unreachable.
    return redirectWithinApp("/login?error=sso_unavailable");
  }
  const response = NextResponse.redirect(begun.url, 302);
  setAttemptCookie(response, provider, begun.cookie);
  return response;
}
