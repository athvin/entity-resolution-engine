import { NextResponse } from "next/server";

import { signupStatus } from "@/lib/auth/signup-status";
import { BffFailure, requireIdentity, respond } from "@/lib/bff/proxy";

/**
 * `GET /api/auth/signup/status?org=` — the real provisioning phase of the
 * founder's own workspace (#1402). Session-checked here, in the handler; only
 * the founder may read it.
 */
export async function GET(request: Request): Promise<NextResponse> {
  return respond(async () => {
    const identity = await requireIdentity();
    const org = new URL(request.url).searchParams.get("org");
    if (!org) throw new BffFailure(422, "validation", "org is required");
    return NextResponse.json(await signupStatus(org, identity.user.id), {
      headers: { "cache-control": "no-store" },
    });
  });
}
