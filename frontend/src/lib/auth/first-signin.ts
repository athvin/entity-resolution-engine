import "server-only";
import { and, eq, isNull } from "drizzle-orm";

import { writeAnonymousAudit } from "@/lib/bff/audit";
import { hashToken } from "@/lib/bff/members";
import { db, schema } from "@/lib/db";
import { env } from "@/lib/env";
import type { GoogleClaims, PendingSso } from "./google-sso";
import type { SignInResult } from "./google-signin";
import { sealPendingIdentity } from "./pending-identity";

/**
 * The first-sign-in router (#1400): the ONE place that decides what a verified
 * Google account with no identity yet means — a member joining an existing
 * workspace, or a founder who needs a new one.
 *
 * Getting this wrong is expensive in both directions: a member sent down the
 * founder path creates a stray duplicate tenant their colleagues cannot see,
 * and a founder sent down the member path is stuck. So the checks run in a
 * fixed order and the first match wins (epic #1396):
 *
 *   1. an identity already exists      — never reaches here; asserted
 *   2. the staff domain                 — the staff rule (#1401)
 *   3. an invite link in the attempt    — /join, for that invite
 *   4. pending invites for the email    — /join, every one of them
 *   5. an account with the same email   — refused; never auto-linked
 *   6. anyone else                      — /welcome, or "ask your admin"
 *
 * Nothing here creates a user. The verified claims go into the sealed
 * pending-identity cookie and the row is written only when the person commits
 * (Join, or finishing /welcome), so abandoning either leaves nothing behind.
 *
 * Email matching is exact on the lowercased address — no Gmail dot or plus
 * folding — and the claims reaching here are already `email_verified === true`
 * (google-sso.ts refuses anything else), which is what makes an email match
 * a sound way to recognise a pending invite at all.
 */

export type FirstSignInPath =
  | "staff"
  | "invite_link"
  | "invite_email"
  | "invite_expired"
  | "invite_other_email"
  | "password_conflict"
  | "founder"
  | "no_access";

/** The router's answer: a target, plus the pending identity to hold. */
export interface RoutedSignIn extends SignInResult {
  readonly pendingIdentity?: string;
  readonly path: FirstSignInPath;
}

/** Staff: Google's `hd` AND the email's domain are the staff domain (#1401). */
export function isStaffAccount(claims: GoogleClaims, staffDomain: string): boolean {
  const emailDomain = claims.email.slice(claims.email.lastIndexOf("@") + 1);
  return claims.hd === staffDomain && emailDomain === staffDomain;
}

async function audit(path: FirstSignInPath, org: string | null): Promise<void> {
  // The org where there is one, and never the email (#1400 step 6).
  await writeAnonymousAudit("auth.first_signin", { provider: "google", path, org });
}

async function routed(
  path: FirstSignInPath,
  target: string,
  org: string | null,
  claims: GoogleClaims | null,
  invite: string | null = null,
): Promise<RoutedSignIn> {
  await audit(path, org);
  if (!claims) return { target, path };
  return {
    target,
    path,
    pendingIdentity: sealPendingIdentity({ ...claims, invite }),
  };
}

export async function firstSignIn(
  claims: GoogleClaims,
  pending: PendingSso,
): Promise<RoutedSignIn> {
  const database = await db();
  const now = Date.now();

  // 1. The callback handles a known identity; reaching here with one would mean
  //    the router could match a returning user to some OTHER account.
  const known = await database
    .select({ id: schema.identities.id })
    .from(schema.identities)
    .where(and(eq(schema.identities.provider, "google"), eq(schema.identities.subject, claims.sub)))
    .limit(1);
  if (known.length > 0) throw new Error("first-sign-in router reached with a known identity");

  // 2. Staff. The grant itself is #1401's; until it lands a staff account is
  //    neither a member nor a founder, so it is turned away rather than
  //    offered a workspace.
  if (isStaffAccount(claims, env().ERWEB_STAFF_GOOGLE_DOMAIN)) {
    return routed("staff", "/login?error=sso_no_access", null, null);
  }

  // 3. The invite link the person arrived with.
  if (pending.invite) {
    const rows = await database
      .select()
      .from(schema.invites)
      .where(
        and(
          eq(schema.invites.tokenHash, hashToken(pending.invite)),
          isNull(schema.invites.acceptedAt),
        ),
      )
      .limit(1);
    const invite = rows[0];
    if (invite) {
      if (invite.email !== claims.email) {
        return routed("invite_other_email", "/login?error=sso_invite_email", invite.org, null);
      }
      if (invite.expiresAt.getTime() <= now) {
        return routed("invite_expired", "/join", invite.org, claims, pending.invite);
      }
      return routed("invite_link", "/join", invite.org, claims, pending.invite);
    }
    // An unknown or used token says nothing about this person; fall through.
  }

  // 4. Pending invites for this verified address.
  const invites = await database
    .select({ org: schema.invites.org, expiresAt: schema.invites.expiresAt })
    .from(schema.invites)
    .where(and(eq(schema.invites.email, claims.email), isNull(schema.invites.acceptedAt)))
    .orderBy(schema.invites.org);
  const live = invites.filter((invite) => invite.expiresAt.getTime() > now);
  if (live.length > 0) return routed("invite_email", "/join", live[0]?.org ?? null, claims);
  if (invites.length > 0) {
    return routed("invite_expired", "/join", invites[0]?.org ?? null, claims);
  }

  // 5. An account already has this address. Signing it in would be the
  //    account-takeover vector; linking is a deliberate act from Profile.
  const account = await database
    .select({ id: schema.users.id })
    .from(schema.users)
    .where(eq(schema.users.email, claims.email))
    .limit(1);
  if (account.length > 0) {
    return routed("password_conflict", "/login?error=sso_password_account", null, null);
  }

  // 6. A founder.
  if (env().ERWEB_SELF_SERVE_SIGNUP_ENABLED) return routed("founder", "/welcome", null, claims);
  return routed("no_access", "/login?error=sso_no_access", null, null);
}
