import type { NextRequest, NextResponse } from "next/server";

import { joinWithProvider } from "@/lib/bff/invitations";
import { respond } from "@/lib/bff/proxy";
import { env } from "@/lib/env";

/** Accept workspace offers with the verified sign-in kept by the callback. */
export function POST(request: NextRequest): Promise<NextResponse> {
  return respond(async () => {
    if (env().ERWEB_DATABASE_URL.startsWith("pglite:")) {
      const { joinFixtureInvitations } = await import("@/lib/db/pglite-invitations");
      return joinFixtureInvitations(request);
    }
    return joinWithProvider(request);
  });
}
