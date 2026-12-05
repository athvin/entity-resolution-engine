import { NextResponse, type NextRequest } from "next/server";

import { beginGoogleSignIn, googleSsoEnabled } from "@/lib/auth/google-sso";
import { safeNextPath } from "@/lib/auth/redirect";
import { identityFromCookies } from "@/lib/auth/session";
import { appOrigin, notFound, redirectWithinApp, setAttemptCookie } from "@/lib/auth/sso-response";

/**
 * `GET /api/auth/sso/google/start` — send the browser to Google (#1399).
 *
 * A GET, not a form POST: the CSP's `form-action 'self'` would report a POST
 * that redirects off-site. Nothing here changes state on our side beyond the
 * attempt cookie, so a cross-site GET can at most start an attempt the victim
 * then has to complete at Google's account chooser themselves.
 *
 * Query: `next` (a same-origin path, through `safeNextPath`), `invite` (an
 * invite token for #1400's router), `intent=link` (attach Google to the
 * signed-in account — requires a session now, and again at the callback).
 */

/** Invite tokens are 32 random bytes, base64url: 43 characters. */
const INVITE_TOKEN = /^[A-Za-z0-9_-]{20,128}$/;

export async function GET(request: NextRequest): Promise<NextResponse> {
  if (!googleSsoEnabled()) return notFound();
  const params = request.nextUrl.searchParams;
  const intent = params.get("intent") === "link" ? "link" : "login";
  const next = safeNextPath(params.get("next"), appOrigin());
  const rawInvite = params.get("invite");
  const invite = rawInvite && INVITE_TOKEN.test(rawInvite) ? rawInvite : null;

  let linkUserId: string | null = null;
  if (intent === "link") {
    const identity = await identityFromCookies();
    if (!identity) return redirectWithinApp("/login");
    linkUserId = identity.user.id;
  }

  let begun: Awaited<ReturnType<typeof beginGoogleSignIn>>;
  try {
    begun = await beginGoogleSignIn({ next, invite, intent, linkUserId });
  } catch {
    // Discovery failed: Google (or the configured issuer) is unreachable.
    return redirectWithinApp("/login?error=sso_unavailable");
  }
  const response = NextResponse.redirect(begun.url, 302);
  setAttemptCookie(response, begun.cookie);
  return response;
}
