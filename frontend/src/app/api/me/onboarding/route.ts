import { NextResponse } from "next/server";

import { patchOnboarding, readOnboarding, workspaceName } from "@/lib/bff/onboarding";
import { BffFailure, requireIdentity, respond } from "@/lib/bff/proxy";
import type { Identity } from "@/lib/auth/session";
import { parsePatch } from "@/lib/domain/onboarding";

/**
 * The signed-in user's first-run state in one workspace (#1404).
 *
 *   GET   /api/me/onboarding?org=<org>  → { onboarding: OnboardingState | null, workspace }
 *   PATCH /api/me/onboarding            ← { org, kind, offered?, started?, completed?, dismissed?, lastStep? }
 *
 * Guarded by the session and by a membership of that org, which is the whole
 * authorisation: the row is the caller's own, keyed by their user id, so there
 * is nobody else's to reach.
 *
 * - **A non-member gets a 404**, as every org route does, so the answer says
 *   nothing about which workspaces exist. That covers a super admin reaching a
 *   workspace through the operator path: they have no membership there, and
 *   so no tour.
 * - **An impersonating session is never offered a tour and writes nothing.**
 *   Viewing as a tenant shows what the tenant sees, and a tenant's first-run
 *   card is about the tenant's own first time, not the operator's.
 */

function requireMembership(identity: Identity, org: string): void {
  if (!identity.memberships.some((membership) => membership.org === org)) {
    throw new BffFailure(404, "not_found", "no such workspace");
  }
}

export async function GET(request: Request) {
  return respond(async () => {
    const identity = await requireIdentity();
    const org = new URL(request.url).searchParams.get("org") ?? "";
    if (identity.impersonating) return NextResponse.json({ onboarding: null, workspace: org });
    requireMembership(identity, org);
    return NextResponse.json({
      onboarding: await readOnboarding(identity.user.id, org),
      workspace: await workspaceName(org),
    });
  });
}

export async function PATCH(request: Request) {
  return respond(async () => {
    const identity = await requireIdentity();
    if (identity.impersonating) {
      throw new BffFailure(
        403,
        "forbidden",
        "tour progress is not recorded while viewing as a tenant",
      );
    }
    const patch = parsePatch(await request.json().catch(() => null));
    if (!patch) throw new BffFailure(422, "validation", "not a first-run state change");
    requireMembership(identity, patch.org);
    const after = await patchOnboarding(identity.user.id, patch);
    if (!after) throw new BffFailure(404, "not_found", "no first-run state in this workspace");
    return NextResponse.json({ onboarding: after });
  });
}
