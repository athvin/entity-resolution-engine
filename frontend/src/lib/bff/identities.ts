import "server-only";
import { cookies } from "next/headers";
import { NextResponse } from "next/server";

import { SESSION_COOKIE } from "@/lib/auth/session";
import { env } from "@/lib/env";
import { BffFailure } from "./proxy";
import { upstreamFetch } from "./upstream";

export async function signInMethodsRequest(request: Request): Promise<NextResponse> {
  if (env().ERWEB_DATABASE_URL.startsWith("pglite:")) {
    const { fixtureMethods } = await import("@/lib/db/pglite-identities");
    return fixtureMethods(request);
  }
  const token = (await cookies()).get(SESSION_COOKIE)?.value;
  if (!token) throw new BffFailure(401, "unauthorized", "sign in to continue");
  const response = await upstreamFetch({
    path: "/internal/web/identities",
    authorization: `Session ${token}`,
    method: request.method,
    json:
      request.method === "DELETE"
        ? ((await request.json().catch(() => null)) as unknown)
        : undefined,
  });
  const headers = { "content-type": "application/json", "cache-control": "no-store" };
  return new NextResponse(response.body, { status: response.status, headers });
}
