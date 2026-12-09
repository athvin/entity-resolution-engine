import "server-only";
import { cookies } from "next/headers";
import { NextResponse } from "next/server";
import { z } from "zod";

import { PENDING_IDENTITY_COOKIE, pendingIdentityCookieOptions } from "@/lib/auth/pending-identity";
import { SESSION_COOKIE, sessionCookieOptions } from "@/lib/auth/session";
import { isBffError } from "./errors";
import { BffFailure } from "./proxy";
import { upstreamFetch } from "./upstream";

const registered = z.object({
  org: z.string(),
  state: z.enum(["provisioning", "failed"]),
  session_token: z.string(),
});

async function signupRequest(
  operation: "workspace" | "status" | "retry",
  json: unknown,
  session?: string,
): Promise<{ body: unknown; status: number }> {
  const response = await upstreamFetch({
    path: `/internal/web/signup/${operation}`,
    method: "POST",
    authorization: session ? `Session ${session}` : null,
    json,
  });
  const body: unknown = await response.json();
  if (!response.ok) {
    if (isBffError(body) && typeof body.message === "string") {
      throw new BffFailure(response.status, body.code, body.message, { detail: body.detail });
    }
    throw new BffFailure(502, "internal", "the account service returned an unexpected response");
  }
  return { body, status: response.status };
}

export async function registerWorkspace(request: Request): Promise<NextResponse> {
  const pending = (await cookies()).get(PENDING_IDENTITY_COOKIE)?.value;
  const input: unknown = await request.json().catch(() => null);
  const { body, status } = await signupRequest("workspace", { pending, input });
  const { session_token, ...result } = registered.parse(body);
  const response = NextResponse.json(result, { status, headers: { "cache-control": "no-store" } });
  response.cookies.set(SESSION_COOKIE, session_token, sessionCookieOptions());
  response.cookies.set(PENDING_IDENTITY_COOKIE, "", pendingIdentityCookieOptions(0));
  return response;
}

export async function workspaceProvisioning(
  operation: "status" | "retry",
  input: unknown,
): Promise<NextResponse> {
  const session = (await cookies()).get(SESSION_COOKIE)?.value;
  const { body, status } = await signupRequest(operation, input, session);
  return NextResponse.json(body, { status, headers: { "cache-control": "no-store" } });
}
