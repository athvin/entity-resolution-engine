import { eq } from "drizzle-orm";
import { NextResponse } from "next/server";
import { ulid } from "ulidx";
import { z } from "zod";

import { landingPath } from "@/lib/auth/landing";
import { passwordWrite } from "@/lib/auth/password-write";
import { verifyPassword } from "@/lib/auth/password";
import { createSession, SESSION_COOKIE, sessionCookieOptions } from "@/lib/auth/session";
import { BffFailure, respond } from "@/lib/bff/proxy";
import { db, schema } from "@/lib/db";

const credentialsSchema = z.object({ email: z.string().min(3), password: z.string().min(1) });

export async function POST(request: Request): Promise<NextResponse> {
  return respond(async () => {
    const parsed = credentialsSchema.safeParse(await request.json().catch(() => null));
    if (!parsed.success) {
      throw new BffFailure(422, "validation", "email and password are required");
    }
    const database = await db();
    const rows = await database
      .select()
      .from(schema.users)
      .where(eq(schema.users.email, parsed.data.email.toLowerCase()))
      .limit(1);
    const user = rows[0];
    // Verified unconditionally — against a decoy when there is no user or no
    // password (a Google-only account) — so every failure mode costs the same
    // argon2 verification and none of them can be told apart by timing.
    const passwordMatches = await verifyPassword(user?.passwordHash, parsed.data.password);
    if (user === undefined || user.disabledAt !== null || !passwordMatches) {
      // One message for every failure mode: login errors do not explain
      // themselves, and in particular never say "this account uses Google".
      throw new BffFailure(401, "unauthorized", "invalid email or password");
    }
    const { token, account } = await passwordWrite(database, user.id, async (tx) => {
      const [account] = await tx
        .select()
        .from(schema.users)
        .where(eq(schema.users.id, user.id))
        .for("share");
      if (!account || account.disabledAt !== null || account.passwordHash !== user.passwordHash) {
        throw new BffFailure(401, "unauthorized", "invalid email or password");
      }
      const token = await createSession(account.id, {}, tx);
      await tx.insert(schema.audit).values({
        id: ulid().toLowerCase(),
        userId: account.id,
        actingRole: account.isSuperAdmin ? "super_admin" : "user",
        action: "auth.login",
        detail: { method: "password" },
      });
      return { token, account };
    });

    const response = NextResponse.json({ ok: true, redirect: await landingPath(account) });
    response.cookies.set(SESSION_COOKIE, token, sessionCookieOptions());
    return response;
  });
}
