import "server-only";
import { and, eq } from "drizzle-orm";
import { ulid } from "ulidx";

import { writeAnonymousAudit, writeAudit } from "@/lib/bff/audit";
import { db, schema } from "@/lib/db";
import { env } from "@/lib/env";
import type { GoogleClaims, PendingSso, SsoFailureReason } from "./google-sso";
import { landingPath } from "./landing";
import { safeNextPath } from "./redirect";
import { createSession, type Identity } from "./session";
import { recheckStaff, STAFF_SESSION_MS } from "./staff";

/**
 * What a verified Google account means to the product (#1399).
 *
 * The protocol is `google-sso.ts`; this is the decision after it, and it makes
 * exactly two:
 *
 * - **Sign in.** The Google subject is already linked to a user → a session,
 *   landing where password login would. Keyed on `(google, sub)` only. The
 *   staff rule is re-run first (#1401), so a super admin granted by the
 *   domain who has left it loses the grant before any session exists.
 * - **Link.** A signed-in user attaches a Google account to themselves, from
 *   Settings → Profile.
 *
 * It deliberately does NOT decide what happens to a Google account that is
 * linked to nobody. Matching it to a user by email would be the
 * account-takeover vector — a password account `a@x.com` must never be
 * signed into because a Google account says it is `a@x.com` — so an unknown
 * subject goes to the first-sign-in router (#1400), and never creates a
 * session here.
 */

export interface SignInResult {
  /** A same-origin path. */
  readonly target: string;
  /** Set only when a session was created. */
  readonly sessionToken?: string;
  /** The session cookie's Max-Age, when the session is absolute (#1401). */
  readonly sessionMaxAgeSeconds?: number;
  /** The sealed pending identity, when the first-sign-in router holds one. */
  readonly pendingIdentity?: string;
}

async function failed(
  reason: SsoFailureReason,
  code: string,
  userId: string | null = null,
): Promise<SignInResult> {
  await writeAnonymousAudit("auth.sso.failed", { provider: "google", reason }, userId);
  return { target: `/login?error=${code}` };
}

/** `intent=login`: a returning user, or the first-sign-in router. */
export async function signInWithGoogle(
  claims: GoogleClaims,
  pending: PendingSso,
  origin: string,
  firstSignIn: (claims: GoogleClaims, pending: PendingSso) => Promise<SignInResult>,
): Promise<SignInResult> {
  const database = await db();
  const rows = await database
    .select({ identityId: schema.identities.id, user: schema.users })
    .from(schema.identities)
    .innerJoin(schema.users, eq(schema.identities.userId, schema.users.id))
    .where(and(eq(schema.identities.provider, "google"), eq(schema.identities.subject, claims.sub)))
    .limit(1);
  const found = rows[0];
  if (!found) return firstSignIn(claims, pending);

  const { user } = found;
  if (user.disabledAt !== null) return failed("account_disabled", "sso_disabled", user.id);

  await database
    .update(schema.identities)
    .set({ lastLoginAt: new Date() })
    .where(eq(schema.identities.id, found.identityId));
  const standing = await recheckStaff(user, claims, env().ERWEB_STAFF_GOOGLE_DOMAIN);
  const sessionToken = await createSession(
    user.id,
    standing.staffSession ? { absoluteMs: STAFF_SESSION_MS } : {},
  );
  await database.insert(schema.audit).values({
    id: ulid().toLowerCase(),
    userId: user.id,
    actingRole: standing.isSuperAdmin ? "super_admin" : "user",
    action: "auth.login",
    detail: { method: "google" },
  });
  // Arrived from an invite link: back to that invite, now signed in, where
  // accepting it adds the membership and nothing else (#1400 step 5).
  const fromInvite = pending.invite ? `/invite/${pending.invite}` : null;
  const landing = standing.staffSession
    ? "/admin"
    : await landingPath({ id: user.id, isSuperAdmin: standing.isSuperAdmin });
  const target = safeNextPath(pending.next, origin) ?? fromInvite ?? landing;
  if (!standing.staffSession) return { target, sessionToken };
  return { target, sessionToken, sessionMaxAgeSeconds: STAFF_SESSION_MS / 1000 };
}

function withQuery(path: string, name: string, value: string, origin: string): string {
  const url = new URL(path, origin);
  url.searchParams.set(name, value);
  return `${url.pathname}${url.search}${url.hash}`;
}

/**
 * `intent=link`: attach this Google account to the signed-in user.
 *
 * The session is checked AGAIN here, against the user who started the attempt:
 * a link must be completed by the same person in the same browser session, or
 * a link started by one account could be finished into another.
 */
export async function linkGoogle(
  claims: GoogleClaims,
  pending: PendingSso,
  identity: Identity | null,
  origin: string,
): Promise<SignInResult> {
  if (!identity || identity.user.id !== pending.linkUserId) {
    return failed("link_session_mismatch", "sso_state", pending.linkUserId);
  }
  const back = safeNextPath(pending.next, origin) ?? "/";
  const database = await db();
  const existing = await database
    .select({ userId: schema.identities.userId })
    .from(schema.identities)
    .where(and(eq(schema.identities.provider, "google"), eq(schema.identities.subject, claims.sub)))
    .limit(1);
  const owner = existing[0]?.userId;
  if (owner !== undefined && owner !== identity.user.id) {
    await writeAnonymousAudit(
      "auth.sso.failed",
      { provider: "google", reason: "link_taken" },
      identity.user.id,
    );
    return { target: withQuery(back, "google", "taken", origin) };
  }
  if (owner === undefined) {
    await database.insert(schema.identities).values({
      id: ulid().toLowerCase(),
      userId: identity.user.id,
      provider: "google",
      subject: claims.sub,
      emailAtLink: claims.email,
      hdAtLink: claims.hd,
    });
    await writeAudit(identity, "auth.identity.link", { provider: "google" });
  }
  return { target: withQuery(back, "google", "linked", origin) };
}
