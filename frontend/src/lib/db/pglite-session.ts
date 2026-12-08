import "server-only";
import { and, eq, gt, isNull } from "drizzle-orm";

import type { Identity } from "@/lib/auth/session";
import { db, schema } from "@/lib/db";

/** Session service fixture for the in-process PGlite database used by the
 * frontend-only tests. The Postgres deployment resolves sessions in Rust. */
const SLIDE_AFTER_MS = 60 * 60 * 1000;
const expiry = () => new Date(Date.now() + 30 * 24 * 60 * 60 * 1000);

export async function revokeFixtureSession(hash: string): Promise<void> {
  const database = await db();
  await database.delete(schema.sessions).where(eq(schema.sessions.tokenHash, hash));
}

export async function readFixtureIdentity(hash: string): Promise<Identity | null> {
  const database = await db();
  const rows = await database
    .select({ session: schema.sessions, user: schema.users })
    .from(schema.sessions)
    .innerJoin(schema.users, eq(schema.sessions.userId, schema.users.id))
    .where(
      and(
        eq(schema.sessions.tokenHash, hash),
        gt(schema.sessions.expiresAt, new Date()),
        isNull(schema.users.disabledAt),
      ),
    )
    .limit(1);
  const row = rows[0];
  if (!row) return null;

  if (Date.now() - row.session.lastSeenAt.getTime() > SLIDE_AFTER_MS) {
    await database
      .update(schema.sessions)
      .set(
        row.session.absoluteExpiry
          ? { lastSeenAt: new Date() }
          : { lastSeenAt: new Date(), expiresAt: expiry() },
      )
      .where(eq(schema.sessions.id, row.session.id));
  }

  // A super admin granted by the staff domain (#1401) is one only on a session
  // that cannot outlive its 12 hours. The Google callback is the only thing
  // that creates such a user's sessions, and it always makes them absolute —
  // this holds the bound even if some later path forgets to.
  const isSuperAdmin =
    row.user.isSuperAdmin &&
    (row.user.superAdminSource !== "google_domain" || row.session.absoluteExpiry);

  const memberships = await database
    .select({ org: schema.orgMembers.org, role: schema.orgMembers.role })
    .from(schema.orgMembers)
    .where(eq(schema.orgMembers.userId, row.user.id))
    .orderBy(schema.orgMembers.org);

  const impersonation =
    row.session.impersonatingOrg &&
    row.session.impersonatedRole &&
    row.session.impersonationExpiresAt &&
    row.session.impersonationExpiresAt.getTime() > Date.now()
      ? {
          org: row.session.impersonatingOrg,
          role: row.session.impersonatedRole,
          expiresAt: row.session.impersonationExpiresAt,
        }
      : null;

  return {
    sessionId: row.session.id,
    user: {
      id: row.user.id,
      email: row.user.email,
      displayName: row.user.displayName,
      isSuperAdmin,
      superAdminSource: isSuperAdmin ? (row.user.superAdminSource ?? "manual") : null,
    },
    memberships,
    impersonating: impersonation,
  };
}
