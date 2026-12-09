import { NextResponse } from "next/server";

import { signupStatus } from "@/lib/auth/signup-status";
import { BffFailure, requireIdentity, respond } from "@/lib/bff/proxy";
import { workspaceProvisioning } from "@/lib/bff/signup";
import { env } from "@/lib/env";

/**
 * `GET /api/auth/signup/status?org=` — the real provisioning phase of the
 * founder's own workspace (#1402). Session-checked here, in the handler; only
 * the founder may read it.
 */
export async function GET(request: Request): Promise<NextResponse> {
  return respond(async () => {
    const org = new URL(request.url).searchParams.get("org");
    if (!env().ERWEB_DATABASE_URL.startsWith("pglite:")) {
      return workspaceProvisioning("status", { org });
    }
    const identity = await requireIdentity();
    if (!org) throw new BffFailure(422, "validation", "org is required");
    return NextResponse.json(await signupStatus(org, identity.user.id), {
      headers: { "cache-control": "no-store" },
    });
  });
}
