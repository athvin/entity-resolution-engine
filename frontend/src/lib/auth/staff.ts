import "server-only";
import { eq } from "drizzle-orm";
import { ulid } from "ulidx";

import { db, schema, type Db } from "@/lib/db";
import { currentRequestContext } from "@/lib/telemetry/context";
import { traceIdOf } from "@/lib/telemetry/traceparent";
import type { ProviderClaims } from "./sso-providers";

/**
 * The staff rule (#1401): a dupezero.com Google Workspace account is a super
 * admin — the most powerful role in the product, and the only one this app
 * grants without a human doing it. So the grant rests on what Google asserts
 * about the ORGANISATION, never on what the address looks like:
 *
 * - the ID token's `hd` claim is the staff domain — Google sets it only for an
 *   account a Workspace in that domain administers, so a Gmail account (no
 *   `hd`) or a consumer Google account registered on an @dupezero.com address
 *   can never pass;
 * - the email's domain is the staff domain too, exactly — not a subdomain;
 * - the email is verified;
 * - and the sign-in is Google's (#1843). `hd` is Google's claim, and no other
 *   registry entry can grant staff however its mapper fills the claims — the
 *   protocol layer sets `provider` from the route's entry, never the mapper.
 *   So a `google_domain` super admin who signs in through another provider
 *   does not pass, and the re-check below revokes the grant as it would for
 *   a leaver; the next Google sign-in restores it.
 *
 * And because Google does not tell us when someone leaves:
 *
 * - a `google_domain` grant is re-checked on EVERY sign-in and revoked when it
 *   no longer holds, ending every session it rode on;
 * - every session it rides lasts `STAFF_SESSION_MS` from creation and never
 *   slides, which bounds how long a removed account keeps access;
 * - only a password-less account is ever granted. A password session never
 *   passes through Google, so it could be neither re-checked nor bounded;
 * - a `manual` grant (NULL reads as manual) is never touched by this rule.
 */

/** A staff session's whole life, from creation; it never slides. */
export const STAFF_SESSION_MS = 12 * 60 * 60 * 1000;

/** The one provider whose accounts can be staff. */
export const STAFF_PROVIDER = "google";

/** What the staff test reads from a sign-in. */
export type StaffClaims = Pick<ProviderClaims, "provider" | "email" | "hd" | "emailVerified">;

/** The staff test: Google, `hd`, the email's domain, and `email_verified` — all four. */
export function isStaffAccount(claims: StaffClaims, staffDomain: string): boolean {
  if (claims.provider !== STAFF_PROVIDER) return false;
  if (!claims.emailVerified || staffDomain === "") return false;
  const at = claims.email.lastIndexOf("@");
  // No "@", or nothing before it, is not an address — and certainly not staff.
  if (at < 1) return false;
  return claims.hd === staffDomain && claims.email.slice(at + 1) === staffDomain;
}

type StaffAuditAction = "user.super_admin.granted" | "user.super_admin.revoked";

/** The audit row for a grant or revocation: the subject is the user, the actor the rule. */
async function auditStaff(
  database: Pick<Db, "insert">,
  userId: string,
  action: StaffAuditAction,
): Promise<void> {
  await database.insert(schema.audit).values({
    id: ulid().toLowerCase(),
    userId,
    actingRole: "system",
    action,
    detail: { reason: "google_domain" },
    traceId: traceIdOf(currentRequestContext()?.traceparent),
  });
}

/**
 * First sign-in of a staff account (the router's step 2, #1400): a
 * password-less super admin granted by `google_domain`, and its identity, in
 * one transaction. Returns the new user's id, or null when an account already
 * has the address — which is never attached to (the account-takeover vector).
 */
export async function createStaffUser(claims: ProviderClaims): Promise<string | null> {
  const database = await db();
  return database.transaction(async (tx) => {
    const existing = await tx
      .select({ id: schema.users.id })
      .from(schema.users)
      .where(eq(schema.users.email, claims.email))
      .limit(1);
    if (existing.length > 0) return null;
    const userId = ulid().toLowerCase();
    await tx.insert(schema.users).values({
      id: userId,
      email: claims.email,
      passwordHash: null,
      displayName: claims.name ?? claims.email,
      isSuperAdmin: true,
      superAdminSource: "google_domain",
    });
    await tx.insert(schema.identities).values({
      id: ulid().toLowerCase(),
      userId,
      provider: claims.provider,
      subject: claims.subject,
      emailAtLink: claims.email,
      hdAtLink: claims.hd,
      lastLoginAt: new Date(),
    });
    await auditStaff(tx, userId, "user.super_admin.granted");
    return userId;
  });
}

/** Where a returning user stands after the re-check. */
export interface StaffStanding {
  readonly isSuperAdmin: boolean;
  /** The session to create rides a domain grant: absolute, 12 hours. */
  readonly staffSession: boolean;
}

/**
 * Re-run the staff test for a returning sign-in (#1401 step 3), before
 * the session is created, and apply what it says:
 *
 * - a `google_domain` grant that no longer passes is revoked, and every
 *   session the user holds is ended — none of them outlives the power it
 *   carried;
 * - a password-less account that passes and is not a super admin is granted
 *   (an account revoked earlier and back in the Workspace);
 * - anything else — above all a `manual` grant — is left exactly as it is.
 */
export async function recheckStaff(
  user: {
    readonly id: string;
    readonly isSuperAdmin: boolean;
    readonly superAdminSource: "manual" | "google_domain" | null;
    readonly passwordHash: string | null;
  },
  claims: StaffClaims,
  staffDomain: string,
): Promise<StaffStanding> {
  const passes = isStaffAccount(claims, staffDomain);
  const domainGrant = user.isSuperAdmin && user.superAdminSource === "google_domain";
  const database = await db();

  if (domainGrant && !passes) {
    await database.transaction(async (tx) => {
      await tx
        .update(schema.users)
        .set({ isSuperAdmin: false, superAdminSource: null })
        .where(eq(schema.users.id, user.id));
      await tx.delete(schema.sessions).where(eq(schema.sessions.userId, user.id));
      await auditStaff(tx, user.id, "user.super_admin.revoked");
    });
    return { isSuperAdmin: false, staffSession: false };
  }
  if (domainGrant) return { isSuperAdmin: true, staffSession: true };

  if (!user.isSuperAdmin && passes && user.passwordHash === null) {
    await database.transaction(async (tx) => {
      await tx
        .update(schema.users)
        .set({ isSuperAdmin: true, superAdminSource: "google_domain" })
        .where(eq(schema.users.id, user.id));
      await auditStaff(tx, user.id, "user.super_admin.granted");
    });
    return { isSuperAdmin: true, staffSession: true };
  }
  return { isSuperAdmin: user.isSuperAdmin, staffSession: false };
}
