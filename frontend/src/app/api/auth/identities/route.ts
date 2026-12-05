import { NextResponse } from "next/server";
import { z } from "zod";

import { googleSsoEnabled } from "@/lib/auth/google-sso";
import { listIdentities, unlinkIdentity } from "@/lib/auth/identities";
import { writeAudit } from "@/lib/bff/audit";
import { BffFailure, requireIdentity, respond } from "@/lib/bff/proxy";

/**
 * Your own sign-in methods (#1399), for Settings → Profile.
 *
 * Under `api/auth`, which the authz gate exempts as "how a session is
 * obtained" — so the session check is here, in the handler, explicitly: every
 * method requires one, and every query is scoped to the caller's own user id.
 */
export async function GET(): Promise<NextResponse> {
  return respond(async () => {
    const identity = await requireIdentity();
    const methods = await listIdentities(identity.user.id);
    return NextResponse.json({ ...methods, google_available: googleSsoEnabled() });
  });
}

const unlinkSchema = z.object({ id: z.string().min(1).max(64) });

export async function DELETE(request: Request): Promise<NextResponse> {
  return respond(async () => {
    const identity = await requireIdentity();
    const parsed = unlinkSchema.safeParse(await request.json().catch(() => null));
    if (!parsed.success) throw new BffFailure(422, "validation", "id is required");
    const provider = await unlinkIdentity(identity.user.id, parsed.data.id);
    await writeAudit(identity, "auth.identity.unlink", { provider });
    return NextResponse.json({ unlinked: true });
  });
}
