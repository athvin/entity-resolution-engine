import { NextResponse, type NextRequest } from "next/server";
import { ulid } from "ulidx";
import { z } from "zod";

import {
  PENDING_IDENTITY_COOKIE,
  pendingIdentityCookieOptions,
  readPendingIdentity,
} from "@/lib/auth/pending-identity";
import { createSession, SESSION_COOKIE, sessionCookieOptions } from "@/lib/auth/session";
import { registerFounder } from "@/lib/auth/signup";
import { selfServeSignupEnabled } from "@/lib/auth/signup-flags";
import { provisionSelfServe } from "@/lib/bff/provisioning";
import { BffFailure, respond } from "@/lib/bff/proxy";
import { registerWorkspace } from "@/lib/bff/signup";
import { db, schema } from "@/lib/db";
import { env } from "@/lib/env";

/**
 * `POST /api/auth/signup/workspace` — a founder creates their workspace (#1402).
 *
 * Under `api/auth` (the authz gate's "how a session is obtained" exemption):
 * there is no session yet. The credential is the sealed pending-identity
 * cookie only the Google callback writes, and `registerFounder` re-checks every
 * router rule before anything is created. 404 while signup is off.
 *
 * The founder is signed in even when provisioning fails part-way: the account
 * exists by then, and "Try again" needs a session to authorize it. The answer
 * says which (`state`), and /welcome polls the status route either way.
 */
const signupSchema = z.object({
  display_name: z.string().trim().min(2).max(60),
  entity_type: z.enum(["person", "account"]),
  terms_accepted: z.literal(true),
  slug: z.string().min(2).max(48).optional(),
});

export async function POST(request: NextRequest): Promise<NextResponse> {
  if (!env().ERWEB_DATABASE_URL.startsWith("pglite:")) {
    return respond(() => registerWorkspace(request));
  }
  if (!selfServeSignupEnabled()) return NextResponse.json({ detail: "not found" }, { status: 404 });
  return respond(async () => {
    const identity = readPendingIdentity(request.cookies.get(PENDING_IDENTITY_COOKIE)?.value);
    if (!identity) {
      throw new BffFailure(
        401,
        "unauthorized",
        "that sign-in expired — continue with Google again",
      );
    }
    const parsed = signupSchema.safeParse(await request.json().catch(() => null));
    if (!parsed.success) {
      throw new BffFailure(
        422,
        "validation",
        "a workspace name of 2–60 characters, people or accounts, and the terms are required",
      );
    }
    const { org, userId } = await registerFounder(identity, {
      displayName: parsed.data.display_name,
      entityType: parsed.data.entity_type,
      slug: parsed.data.slug,
    });

    let state: "provisioning" | "failed" = "provisioning";
    try {
      await provisionSelfServe({ user: { email: identity.email } }, { org, founderId: userId });
    } catch {
      state = "failed";
    }

    const token = await createSession(userId);
    const database = await db();
    await database.insert(schema.audit).values({
      id: ulid().toLowerCase(),
      userId,
      actingRole: "user",
      actingOrg: org,
      action: "org.self_serve_provision",
      detail: { slug: org, entity_type: parsed.data.entity_type, state },
    });
    const response = NextResponse.json({ org, state }, { status: 201 });
    response.cookies.set(SESSION_COOKIE, token, sessionCookieOptions());
    response.cookies.set(PENDING_IDENTITY_COOKIE, "", pendingIdentityCookieOptions(0));
    return response;
  });
}
