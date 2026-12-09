import "server-only";
import { and, eq, isNotNull, sql } from "drizzle-orm";
import { NextResponse } from "next/server";
import { z } from "zod";

import { passwordWrite } from "@/lib/auth/password-write";
import type { Identity } from "@/lib/auth/session";
import { writeAudit } from "@/lib/bff/audit";
import { ssoEnabled } from "@/lib/auth/sso-config";
import { BffFailure, requireIdentity } from "@/lib/bff/proxy";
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
export async function unlinkIdentity(identity: Identity, identityId: string): Promise<void> {
  const userId = identity.user.id;
  await passwordWrite(await db(), userId, async (tx) => {
    const owned = and(eq(schema.identities.id, identityId), eq(schema.identities.userId, userId));
    const [removed] = await tx
      .delete(schema.identities)
      .where(
        and(
          owned,
          sql`(
            exists (select 1 from ${schema.users} where ${schema.users.id} = ${userId} and ${schema.users.passwordHash} is not null)
            or exists (select 1 from ${schema.identities} where ${schema.identities.userId} = ${userId} and ${schema.identities.id} <> ${identityId})
          )`,
        ),
      )
      .returning({ provider: schema.identities.provider });
    if (!removed) {
      const [remaining] = await tx
        .select({ id: schema.identities.id })
        .from(schema.identities)
        .where(owned);
      if (!remaining)
        throw new BffFailure(404, "not_found", "no such sign-in method on your account");
      throw new BffFailure(
        409,
        "conflict",
        "this is the only way into your account — it has no password, so it cannot be unlinked",
      );
    }
    await writeAudit(
      identity,
      "auth.identity.unlink",
      { provider: removed.provider },
      undefined,
      tx,
    );
  });
}

/** The embedded fixture database has no Rust process connected to it. */
export async function fixtureMethods(request: Request): Promise<NextResponse> {
  const identity = await requireIdentity();
  if (request.method === "GET") {
    const methods = await listIdentities(identity.user.id);
    return NextResponse.json({ ...methods, google_available: ssoEnabled("google") });
  }
  const parsed = unlinkSchema.safeParse(await request.json().catch(() => null));
  if (!parsed.success) throw new BffFailure(422, "validation", "id is required");
  await unlinkIdentity(identity, parsed.data.id);
  return NextResponse.json({ unlinked: true });
}

const unlinkSchema = z.object({ id: z.string().min(1).max(64) });
