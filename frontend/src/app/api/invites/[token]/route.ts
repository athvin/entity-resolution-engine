import type { NextResponse } from "next/server";
import { invitationRequest } from "@/lib/bff/invitations";
import { respond } from "@/lib/bff/proxy";
import { env } from "@/lib/env";

type Context = { params: Promise<{ token: string }> };

export function GET(_request: Request, { params }: Context): Promise<NextResponse> {
  return respond(async () => {
    const { token } = await params;
    if (env().ERWEB_DATABASE_URL.startsWith("pglite:")) {
      const { previewFixtureInvite } = await import("@/lib/db/pglite-invitations");
      return previewFixtureInvite(token);
    }
    return invitationRequest(token);
  });
}

export function POST(request: Request, { params }: Context): Promise<NextResponse> {
  return respond(async () => {
    const { token } = await params;
    if (env().ERWEB_DATABASE_URL.startsWith("pglite:")) {
      const { acceptFixtureInvite } = await import("@/lib/db/pglite-invitations");
      return acceptFixtureInvite(request, token);
    }
    return invitationRequest(token, request);
  });
}
