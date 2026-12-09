import "server-only";
import { NextResponse, type NextRequest } from "next/server";
import { ulid } from "ulidx";
import { z } from "zod";

import { joinInvites } from "@/lib/auth/join";
import {
  PENDING_IDENTITY_COOKIE,
  pendingIdentityCookieOptions,
  readPendingIdentity,
} from "@/lib/auth/pending-identity";
import { db, schema } from "@/lib/db";
import { hashPassword } from "@/lib/auth/password";
import {
  createSession,
  identityFromCookies,
  sessionCookieOptions,
  SESSION_COOKIE,
} from "@/lib/auth/session";
import { acceptInvite, readInvite } from "@/lib/bff/members";
import { BffFailure } from "@/lib/bff/proxy";

export async function previewFixtureInvite(token: string): Promise<NextResponse> {
  return NextResponse.json(await readInvite(token));
}

const acceptSchema = z.object({
  password: z.string().min(12).max(200).optional(),
  display_name: z.string().max(120).optional(),
});

export async function acceptFixtureInvite(request: Request, token: string): Promise<NextResponse> {
  const parsed = acceptSchema.safeParse((await request.json().catch(() => null)) ?? {});
  if (!parsed.success) {
    throw new BffFailure(422, "validation", "password must be at least 12 characters");
  }
  // Whoever is already signed in, if anyone — the existing-account path needs
  // it to prove the acceptor IS the invitee rather than merely holding a link.
  const identity = await identityFromCookies();
  const result = await acceptInvite(
    token,
    parsed.data.password ?? null,
    parsed.data.display_name ?? null,
    hashPassword,
    identity?.user.id ?? null,
  );
  const response = NextResponse.json(result, { status: 201 });
  if (result.created_account) {
    // Only the account we just created, whose password the acceptor chose on
    // this screen, is signed in here. An existing account already had to be
    // signed in to get this far, so it keeps the session it arrived with.
    const sessionToken = await createSession(result.user_id);
    response.cookies.set(SESSION_COOKIE, sessionToken, sessionCookieOptions());
  }
  return response;
}

const joinSchema = z.object({ invite_ids: z.array(z.string().min(1).max(64)).min(1).max(20) });

export async function joinFixtureInvitations(request: NextRequest): Promise<NextResponse> {
  const identity = readPendingIdentity(request.cookies.get(PENDING_IDENTITY_COOKIE)?.value);
  if (!identity) {
    throw new BffFailure(401, "unauthorized", "that sign-in expired — continue with Google again");
  }
  const parsed = joinSchema.safeParse(await request.json().catch(() => null));
  if (!parsed.success) throw new BffFailure(422, "validation", "choose at least one workspace");

  const joined = await joinInvites(identity, parsed.data.invite_ids);
  const token = await createSession(joined.userId);
  const database = await db();
  await database.insert(schema.audit).values({
    id: ulid().toLowerCase(),
    userId: joined.userId,
    actingRole: joined.isSuperAdmin ? "super_admin" : "user",
    action: "auth.join",
    detail: { method: identity.provider, orgs: joined.orgs },
    actingOrg: joined.orgs[0] ?? null,
  });

  const response = NextResponse.json({ ok: true, redirect: `/${joined.orgs[0] ?? ""}` });
  response.cookies.set(SESSION_COOKIE, token, sessionCookieOptions());
  response.cookies.set(PENDING_IDENTITY_COOKIE, "", pendingIdentityCookieOptions(0));
  return response;
}
