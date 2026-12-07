import "server-only";
import { and, eq, isNotNull, sql } from "drizzle-orm";

import { BffFailure } from "@/lib/bff/proxy";
import { db, schema } from "@/lib/db";

/**
 * A signed-in user's own sign-in methods (#1399): the identities linked to
 * them, and whether they have a password.
 */

export interface LinkedIdentity {
  id: string;
  provider: string;
  email_at_link: string;
  created_at: string;
  last_login_at: string | null;
}

export async function listIdentities(
  userId: string,
): Promise<{ identities: LinkedIdentity[]; has_password: boolean }> {
  const database = await db();
  const rows = await database
    .select()
    .from(schema.identities)
    .where(eq(schema.identities.userId, userId))
    .orderBy(schema.identities.createdAt);
  const password = await database
    .select({ id: schema.users.id })
    .from(schema.users)
    .where(and(eq(schema.users.id, userId), isNotNull(schema.users.passwordHash)))
    .limit(1);
  return {
    identities: rows.map((row) => ({
      id: row.id,
      provider: row.provider,
      email_at_link: row.emailAtLink,
      created_at: row.createdAt.toISOString(),
      last_login_at: row.lastLoginAt?.toISOString() ?? null,
    })),
    has_password: password.length > 0,
  };
}

/**
 * Remove one of your own identities — unless it is your last way in.
 *
 * Refused (409) when the account has no password and this is its only
 * identity: unlinking it would leave an account nobody can sign into, which is
 * a lockout the user cannot undo. Someone else's identity is a 404, the same as
 * one that does not exist.
 */
export async function unlinkIdentity(userId: string, identityId: string): Promise<string> {
  const database = await db();
  const rows = await database
    .select({ provider: schema.identities.provider })
    .from(schema.identities)
    .where(and(eq(schema.identities.id, identityId), eq(schema.identities.userId, userId)))
    .limit(1);
  const target = rows[0];
  if (!target) throw new BffFailure(404, "not_found", "no such sign-in method on your account");

  const { identities, has_password } = await listIdentities(userId);
  if (!has_password && identities.length <= 1) {
    throw new BffFailure(
      409,
      "conflict",
      "this is the only way into your account — it has no password, so it cannot be unlinked",
    );
  }
  // Guarded again in the statement: the count must still leave a way in when
  // the delete runs, so two concurrent unlinks cannot both pass the check above.
  const deleted = await database
    .delete(schema.identities)
    .where(
      and(
        eq(schema.identities.id, identityId),
        eq(schema.identities.userId, userId),
        sql`(
          exists (select 1 from ${schema.users} where ${schema.users.id} = ${userId} and ${schema.users.passwordHash} is not null)
          or (select count(*) from ${schema.identities} where ${schema.identities.userId} = ${userId}) > 1
        )`,
      ),
    )
    .returning({ id: schema.identities.id });
  if (deleted.length === 0) {
    throw new BffFailure(
      409,
      "conflict",
      "this is the only way into your account — it has no password, so it cannot be unlinked",
    );
  }
  return target.provider;
}
