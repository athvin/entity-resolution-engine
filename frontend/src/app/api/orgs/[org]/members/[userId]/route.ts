import { cookies } from "next/headers";
import { NextResponse } from "next/server";

import { SESSION_COOKIE } from "@/lib/auth/constants";
import { BffFailure, requireOrgAccess, respond } from "@/lib/bff/proxy";
import { upstreamFetch } from "@/lib/bff/upstream";

type Params = { params: Promise<{ org: string; userId: string }> };

async function changeMembership(request: Request, { params }: Params): Promise<NextResponse> {
  return respond(async () => {
    const { org, userId } = await params;
    await requireOrgAccess(org, "admin");
    const token = (await cookies()).get(SESSION_COOKIE)?.value;
    if (!token) throw new BffFailure(401, "unauthorized", "sign in to continue");
    const upstream = await upstreamFetch({
      path: `/api/orgs/${encodeURIComponent(org)}/members/${encodeURIComponent(userId)}`,
      authorization: `Session ${token}`,
      method: request.method,
      body: request.method === "PATCH" ? (request.body ?? undefined) : undefined,
      contentType: request.headers.get("content-type") ?? undefined,
    });
    return new NextResponse(upstream.body, {
      status: upstream.status,
      headers: { "content-type": "application/json", "cache-control": "no-store" },
    });
  });
}

export { changeMembership as PATCH, changeMembership as DELETE };
