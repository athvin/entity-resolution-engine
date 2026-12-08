import "server-only";
import { cookies } from "next/headers";
import { NextResponse } from "next/server";

import { SESSION_COOKIE } from "@/lib/auth/session";
import { env } from "@/lib/env";
import { BffFailure } from "./proxy";
import { upstreamFetch } from "./upstream";

/** Rust verifies the real actor and commits the session change and audit together. */
export async function impersonationRequest(request: Request): Promise<NextResponse> {
  if (env().ERWEB_DATABASE_URL.startsWith("pglite:")) {
    const { startFixtureView, stopFixtureView } = await import("@/lib/db/pglite-impersonation");
    return request.method === "POST" ? startFixtureView(request) : stopFixtureView();
  }
  const token = (await cookies()).get(SESSION_COOKIE)?.value;
  if (!token) throw new BffFailure(401, "unauthorized", "sign in to continue");
  const response = await upstreamFetch({
    path: "/internal/web/impersonation",
    authorization: `Session ${token}`,
    method: request.method,
    json:
      request.method === "POST" ? ((await request.json().catch(() => null)) as unknown) : undefined,
  });
  return new NextResponse(response.body, {
    status: response.status,
    headers: { "content-type": "application/json", "cache-control": "no-store" },
  });
}
