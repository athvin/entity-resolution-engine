import "server-only";
import { NextResponse } from "next/server";

import { firstSignIn } from "@/lib/auth/first-signin";
import { beginSignIn, completeSignIn } from "@/lib/auth/oidc-sso";
import { safeNextPath } from "@/lib/auth/redirect";
import { identityFromCookies } from "@/lib/auth/session";
import { enabledSsoProvider, ssoClient } from "@/lib/auth/sso-config";
import { appOrigin, notFound, redirectWithinApp, setAttemptCookie } from "@/lib/auth/sso-response";
import { linkProvider, signInWithProvider, type SignInResult } from "@/lib/auth/sso-signin";
import { writeAnonymousAudit } from "@/lib/bff/audit";

const INVITE_TOKEN = /^[A-Za-z0-9_-]{20,128}$/;

/** The embedded test database runs in the web process with the fixture provider registry. */
export async function startFixture(id: string, query: URLSearchParams): Promise<NextResponse> {
  const provider = enabledSsoProvider(id);
  if (!provider) return notFound();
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

export async function finishFixture(
  id: string,
  query: URLSearchParams,
  cookie: string | undefined,
): Promise<SignInResult | null> {
  const provider = enabledSsoProvider(id);
  if (!provider) return null;
  const outcome = await completeSignIn(provider, query, cookie);
  if (!outcome.ok) {
    await writeAnonymousAudit(
      "auth.sso.failed",
      { provider: id, reason: outcome.reason },
      outcome.pending?.linkUserId ?? null,
    );
    return { target: `/login?error=${outcome.code}` };
  }
  const origin = appOrigin(ssoClient(provider));
  if (outcome.pending.intent === "link")
    return linkProvider(outcome.claims, outcome.pending, await identityFromCookies(), origin);
  return signInWithProvider(outcome.claims, outcome.pending, origin, firstSignIn);
}
