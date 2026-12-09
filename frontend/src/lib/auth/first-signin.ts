import "server-only";
import { and, eq, isNull } from "drizzle-orm";

import { writeAnonymousAudit } from "@/lib/bff/audit";
import { hashToken } from "@/lib/bff/members";
import { db, schema } from "@/lib/db";
import { env } from "@/lib/env";
import type { SignInIntent } from "./oidc-sso";
import { sealPendingIdentity } from "./pending-identity";
import { createSession } from "./session";
import type { SignInResult } from "./sso-signin";
import type { ProviderClaims } from "./sso-providers";
import { createStaffUser, isStaffAccount, STAFF_SESSION_MS } from "./staff";

/**
 * The first-sign-in router (#1400): the ONE place that decides what a
 * provider account with no identity yet means — a member joining an existing
 * workspace, or a founder who needs a new one. It reads only the
 * provider-neutral `ProviderClaims` (#1843), so a new registry entry needs no
 * edit here.
 *
 * Getting this wrong is expensive in both directions: a member sent down the
 * founder path creates a stray duplicate tenant their colleagues cannot see,
 * and a founder sent down the member path is stuck. So the checks run in a
 * fixed order and the first match wins (epic #1396):
 *
 *   1. an identity already exists      — never reaches here; asserted
 *   2. the staff domain                 — super admin, the staff rule (#1401)
 *   –  an unverified email              — refused; nothing below may run
 *   3. an invite link in the attempt    — /join, for that invite
 *   4. pending invites for the email    — /join, every one of them
 *   5. an account with the same email   — refused; never auto-linked
 *   6. anyone else                      — /welcome, or "ask your admin"
 *
 * Only staff is created here (there is nothing to commit to: the domain IS the
 * decision). Everyone else's verified claims go into the sealed
 * pending-identity cookie and the row is written only when the person commits
 * (Join, or finishing /welcome), so abandoning either leaves nothing behind.
 *
 * Email matching is exact on the lowercased address — no Gmail dot or plus
 * folding — and **runs only on an address the provider verified** (#1843).
 * Steps 3–6 each match on the email or make it an account's own address,
 * which invites, resets and the never-auto-link rule all key on later: an
 * unverified address joining a workspace through an invite meant for its
 * owner, squatting that owner's address as a founder, or learning from step 5
 * that an account holds it, are all the same failure. So an unverified email
 * stops before step 3. Google refuses one before this is reached; another
 * provider's returning users and links never come here, being keyed on
 * `(provider, subject)` alone.
 */

export type FirstSignInPath =
  | "staff"
  | "unverified"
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

async function audit(provider: string, path: FirstSignInPath, org: string | null): Promise<void> {
  // The org where there is one, and never the email (#1400 step 6).
  await writeAnonymousAudit("auth.first_signin", { provider, path, org });
}

async function routed(
  path: FirstSignInPath,
  target: string,
  org: string | null,
  claims: ProviderClaims,
  hold: boolean,
  invite: string | null = null,
): Promise<RoutedSignIn> {
  await audit(claims.provider, path, org);
  if (!hold) return { target, path };
  return {
    target,
    path,
    pendingIdentity: sealPendingIdentity({
      provider: claims.provider,
      sub: claims.subject,
      email: claims.email,
      hd: claims.hd,
      name: claims.name,
      invite,
    }),
  };
}

export async function firstSignIn(
  claims: ProviderClaims,
  pending: SignInIntent,
): Promise<RoutedSignIn> {
  const database = await db();
  const now = Date.now();

  // 1. The callback handles a known identity; reaching here with one would mean
  //    the router could match a returning user to some OTHER account.
  const known = await database
    .select({ id: schema.identities.id })
    .from(schema.identities)
    .where(
      and(
        eq(schema.identities.provider, claims.provider),
        eq(schema.identities.subject, claims.subject),
      ),
    )
    .limit(1);
  if (known.length > 0) throw new Error("first-sign-in router reached with a known identity");

  // 2. Staff (#1401): a password-less super admin granted by the domain, on a
  //    12-hour session that never slides, landing in the operator console.
  //    An account that already has the address is refused exactly as step 5
  //    refuses it — the domain is no licence to auto-link. Google only, and
  //    verified only: `isStaffAccount` checks both.
  if (isStaffAccount(claims, env().ERWEB_STAFF_GOOGLE_DOMAIN)) {
    const userId = await createStaffUser(claims);
    if (userId === null) {
      return routed("password_conflict", "/login?error=sso_password_account", null, claims, false);
    }
    await audit(claims.provider, "staff", null);
    const sessionToken = await createSession(userId, { absoluteMs: STAFF_SESSION_MS });
    return {
      target: "/admin",
      path: "staff",
      sessionToken,
      sessionMaxAgeSeconds: STAFF_SESSION_MS / 1000,
    };
  }

  // Everything below matches on the email or makes it an account's address.
  if (!claims.emailVerified) {
    return routed("unverified", "/login?error=sso_unverified", null, claims, false);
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
        return routed(
          "invite_other_email",
          "/login?error=sso_invite_email",
          invite.org,
          claims,
          false,
        );
      }
      if (invite.expiresAt.getTime() <= now) {
        return routed("invite_expired", "/join", invite.org, claims, true, pending.invite);
      }
      return routed("invite_link", "/join", invite.org, claims, true, pending.invite);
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
  if (live.length > 0) return routed("invite_email", "/join", live[0]?.org ?? null, claims, true);
  if (invites.length > 0) {
    return routed("invite_expired", "/join", invites[0]?.org ?? null, claims, true);
  }

  // 5. An account already has this address. Signing it in would be the
  //    account-takeover vector; linking is a deliberate act from Profile.
  const account = await database
    .select({ id: schema.users.id })
    .from(schema.users)
    .where(eq(schema.users.email, claims.email))
    .limit(1);
  if (account.length > 0) {
    return routed("password_conflict", "/login?error=sso_password_account", null, claims, false);
  }

  // 6. A founder.
  if (env().ERWEB_SELF_SERVE_SIGNUP_ENABLED) {
    return routed("founder", "/welcome", null, claims, true);
  }
  return routed("no_access", "/login?error=sso_no_access", null, claims, false);
}
