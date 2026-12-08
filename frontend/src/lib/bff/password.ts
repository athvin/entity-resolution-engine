import "server-only";
import { cookies } from "next/headers";
import { NextResponse } from "next/server";
import { z } from "zod";

import { SESSION_COOKIE, sessionCookieOptions } from "@/lib/auth/session";
import { isBffError } from "./errors";
import { BffFailure } from "./proxy";
import { upstreamFetch } from "./upstream";

const loginReply = z.object({ redirect: z.string(), token: z.string().min(1) });

/** The Rust operation authenticates the credential. Only the HTTP-only cookie
 * carries a session token out of the web adapter. */
export async function passwordRequest(
  operation: "login" | "change" | "reset",
  request: Request,
): Promise<NextResponse> {
  let authorization = null;
  if (operation === "change") {
    const token = (await cookies()).get(SESSION_COOKIE)?.value;
    if (!token) throw new BffFailure(401, "unauthorized", "sign in to continue");
    authorization = `Session ${token}`;
  }
  const response = await upstreamFetch({
    path: `/internal/web/password/${operation}`,
    authorization,
    method: "POST",
    json: (await request.json().catch(() => null)) as unknown,
  });
  const body: unknown = await response.json();
  if (!response.ok) {
    if (isBffError(body) && typeof body.message === "string") {
      throw new BffFailure(response.status, body.code, body.message);
    }
    throw new BffFailure(502, "internal", "the account service returned an unexpected response");
  }
  if (operation === "login") {
    const { redirect, token } = loginReply.parse(body);
    const result = NextResponse.json(
      { ok: true, redirect },
      { headers: { "cache-control": "no-store" } },
    );
    result.cookies.set(SESSION_COOKIE, token, sessionCookieOptions());
    return result;
  }
  return NextResponse.json(body, { status: response.status });
}
