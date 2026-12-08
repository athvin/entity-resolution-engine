import { eq, ne, and } from "drizzle-orm";
import { NextResponse } from "next/server";
import { z } from "zod";

import { passwordWrite } from "@/lib/auth/password-write";
import { hashPassword, verifyPassword } from "@/lib/auth/password";
import { writeAudit } from "@/lib/bff/audit";
import { BffFailure, requireIdentity, respond } from "@/lib/bff/proxy";
import { db, schema } from "@/lib/db";

const changeSchema = z.object({
  current_password: z.string().min(1),
  new_password: z.string().min(12).max(200),
});

/** Change your own password. The current one is required — a stolen session
 * must not be enough to take the account over. */
export async function POST(request: Request): Promise<NextResponse> {
  return respond(async () => {
    const identity = await requireIdentity();
    const parsed = changeSchema.safeParse(await request.json().catch(() => null));
    if (!parsed.success) {
      throw new BffFailure(
        422,
        "validation",
        "current_password and a new_password of at least 12 characters are required",
      );
    }
    const database = await db();
    const rows = await database
      .select({ passwordHash: schema.users.passwordHash })
      .from(schema.users)
      .where(eq(schema.users.id, identity.user.id))
      .limit(1);
    const current = rows[0];
    // A Google-only account has no password to change, and setting a FIRST
    // password is a different operation this route does not offer (#1398).
    // The caller is signed in as that account, so saying so leaks nothing.
    if (current && current.passwordHash === null) {
      throw new BffFailure(
        409,
        "conflict",
        "this account signs in with Google and has no password to change",
      );
    }
    if (!current || !(await verifyPassword(current.passwordHash, parsed.data.current_password))) {
      throw new BffFailure(403, "forbidden", "that is not your current password");
    }
    const replacement = await hashPassword(parsed.data.new_password);
    await passwordWrite(database, identity.user.id, async (tx) => {
      const [active] = await tx
        .select({ expires: schema.sessions.expiresAt, account: schema.users })
        .from(schema.sessions)
        .innerJoin(schema.users, eq(schema.sessions.userId, schema.users.id))
        .where(
          and(eq(schema.sessions.id, identity.sessionId), eq(schema.users.id, identity.user.id)),
        )
        .for("share");
      if (!active || active.account.disabledAt || active.expires.getTime() <= Date.now()) {
        throw new BffFailure(401, "unauthorized", "sign in to continue");
      }
      if (active.account.passwordHash !== current.passwordHash) {
        throw new BffFailure(403, "forbidden", "that is not your current password");
      }
      // Readers resolve a session before locking its user. Revoke the other
      // sessions before upgrading the user lock to update the password.
      await tx
        .delete(schema.sessions)
        .where(
          and(
            eq(schema.sessions.userId, identity.user.id),
            ne(schema.sessions.id, identity.sessionId),
          ),
        );
      await tx
        .update(schema.users)
        .set({ passwordHash: replacement })
        .where(eq(schema.users.id, identity.user.id));
      await writeAudit(identity, "auth.password_change", {}, undefined, tx);
    });
    return NextResponse.json({ changed: true });
  });
}
