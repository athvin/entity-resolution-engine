import { NextResponse, type NextRequest } from "next/server";
import { ulid } from "ulidx";
import { z } from "zod";

import { joinInvites } from "@/lib/auth/join";
import {
  PENDING_IDENTITY_COOKIE,
  pendingIdentityCookieOptions,
  readPendingIdentity,
} from "@/lib/auth/pending-identity";
import { createSession, SESSION_COOKIE, sessionCookieOptions } from "@/lib/auth/session";
import { BffFailure, respond } from "@/lib/bff/proxy";
import { db, schema } from "@/lib/db";

/**
 * `POST /api/auth/join` — accept the chosen invites as the Google account held
 * in the pending-identity cookie (#1400), and sign in.
 *
 * Under `api/auth` (the authz gate's "how a session is obtained" exemption):
 * there is no session yet. The credential is the sealed pending-identity
 * cookie, which only the Google callback can write, and every invite accepted
 * must have been sent to that cookie's verified email — `joinInvites` checks
 * both inside one transaction.
 */
const joinSchema = z.object({
  invite_ids: z.array(z.string().min(1).max(64)).min(1).max(20),
  /** Product-update email (#1847): optional, and false unless sent as true. */
  marketing_opt_in: z.boolean().optional(),
});

export async function POST(request: NextRequest): Promise<NextResponse> {
  return respond(async () => {
    const identity = readPendingIdentity(request.cookies.get(PENDING_IDENTITY_COOKIE)?.value);
    if (!identity) {
      throw new BffFailure(
        401,
        "unauthorized",
        "that sign-in expired — continue with Google again",
      );
    }
    const parsed = joinSchema.safeParse(await request.json().catch(() => null));
    if (!parsed.success) throw new BffFailure(422, "validation", "choose at least one workspace");

    const joined = await joinInvites(identity, parsed.data.invite_ids, {
      marketingOptIn: parsed.data.marketing_opt_in === true,
    });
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
  });
}
