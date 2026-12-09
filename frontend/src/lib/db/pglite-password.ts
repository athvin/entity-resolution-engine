import "server-only";
import { and, eq, ne } from "drizzle-orm";
import { NextResponse } from "next/server";
import { ulid } from "ulidx";
import { z } from "zod";
import { landingPath } from "@/lib/auth/landing";
import { hashPassword, verifyPassword } from "@/lib/auth/password";
import { createSession, SESSION_COOKIE, sessionCookieOptions } from "@/lib/auth/session";
import { writeAudit } from "@/lib/bff/audit";
import { BffFailure, requireIdentity } from "@/lib/bff/proxy";
import { confirmPasswordReset, createPasswordReset, resetLink } from "@/lib/bff/members";
import { relayEmail } from "@/lib/bff/relay";
import { db, schema } from "@/lib/db";

/** Local PGlite owns its own in-memory database in the frontend-only test tier. */
const credentialsSchema = z.object({ email: z.string().min(3), password: z.string().min(1) });

export async function fixtureLogin(request: Request): Promise<NextResponse> {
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
  const token = await createSession(user.id);
  await database.insert(schema.audit).values({
    id: ulid().toLowerCase(),
    userId: user.id,
    actingRole: user.isSuperAdmin ? "super_admin" : "user",
    action: "auth.login",
    detail: { method: "password" },
  });

  const response = NextResponse.json({ ok: true, redirect: await landingPath(user) });
  response.cookies.set(SESSION_COOKIE, token, sessionCookieOptions());
  return response;
}

const changeSchema = z.object({
  current_password: z.string().min(1),
  new_password: z.string().min(12).max(200),
});

/** Change your own password. The current one is required — a stolen session
 * must not be enough to take the account over. */
export async function fixtureChange(request: Request): Promise<NextResponse> {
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
  await database
    .update(schema.users)
    .set({ passwordHash: await hashPassword(parsed.data.new_password) })
    .where(eq(schema.users.id, identity.user.id));
  // Every OTHER session ends; this one survives so the user is not logged
  // out of the screen they just used.
  await database
    .delete(schema.sessions)
    .where(
      and(eq(schema.sessions.userId, identity.user.id), ne(schema.sessions.id, identity.sessionId)),
    );
  await writeAudit(identity, "auth.password_change", {});
  return NextResponse.json({ changed: true });
}

const requestSchema = z.object({ email: z.email().max(200) });
const confirmSchema = z.object({
  token: z.string().min(1),
  new_password: z.string().min(12).max(200),
});

/**
 * Request a reset link, or confirm one with `token`.
 *
 * The request half is deliberately enumeration-safe: an unknown address gets
 * the same 202 and the same copy as a known one, so the endpoint cannot be
 * used to discover who has an account.
 */
export async function fixtureReset(request: Request): Promise<NextResponse> {
  const body: unknown = (await request.json().catch(() => null)) ?? {};

  const confirm = confirmSchema.safeParse(body);
  if (confirm.success) {
    await confirmPasswordReset(confirm.data.token, confirm.data.new_password, hashPassword);
    return NextResponse.json({ reset: true });
  }

  const asked = requestSchema.safeParse(body);
  if (!asked.success) {
    throw new BffFailure(
      422,
      "validation",
      "either {email} to request a link, or {token, new_password} to confirm",
    );
  }
  const created = await createPasswordReset(asked.data.email);
  if (created) {
    await relayEmail({
      to: asked.data.email,
      template: "password_reset",
      params: { link: resetLink(created.token) },
    });
  }
  return NextResponse.json(
    { requested: true, message: "if that address has an account, a reset link is on its way" },
    { status: 202 },
  );
}
