import "server-only";
import { cookies } from "next/headers";
import { NextResponse } from "next/server";
import { z } from "zod";

import { PENDING_IDENTITY_COOKIE, pendingIdentityCookieOptions } from "@/lib/auth/pending-identity";
import { SESSION_COOKIE, sessionCookieOptions } from "@/lib/auth/session";
import { PHASES } from "@/lib/domain/welcome-beats";
import { env } from "@/lib/env";
import { isBffError } from "./errors";
import { BffFailure } from "./proxy";
import { upstreamFetch } from "./upstream";

const registered = z.object({
  org: z.string(),
  state: z.enum(["provisioning", "failed"]),
  session_token: z.string(),
});

const resumable = z.object({
  status: z.object({ org: z.string(), phase: z.enum(PHASES), failed: z.boolean() }),
  email: z.string(),
  person_name: z.string(),
  workspace_name: z.string(),
  entity_type: z.enum(["person", "account"]),
  resume_on_entry: z.boolean(),
});

async function signupRequest(
  operation: "workspace" | "status" | "resume" | "retry",
  json: unknown,
  session?: string,
): Promise<{ body: unknown; status: number }> {
  const response = await upstreamFetch({
    path: `/internal/web/signup/${operation}`,
    method: "POST",
    authorization: session ? `Session ${session}` : null,
    json,
  });
  // An older control plane may return an empty 404 during a partial rollback.
  if (operation === "resume" && response.status === 404) return { body: null, status: 404 };
  const body: unknown = await response.json();
  if (!response.ok) {
    if (isBffError(body) && typeof body.message === "string") {
      throw new BffFailure(response.status, body.code, body.message, { detail: body.detail });
    }
    throw new BffFailure(502, "internal", "the account service returned an unexpected response");
  }
  return { body, status: response.status };
}

/** Read the founder's setup from Rust when they return in a new tab or session. */
export async function workspaceResume(org: string): Promise<z.infer<typeof resumable> | null> {
  if (env().ERWEB_DATABASE_URL.startsWith("pglite:")) return null;
  const session = (await cookies()).get(SESSION_COOKIE)?.value;
  if (!session) return null;
  try {
    const { body, status } = await signupRequest("resume", { org }, session);
    return status === 404 ? null : resumable.parse(body);
  } catch (cause) {
    if (cause instanceof BffFailure && cause.status === 401) return null;
    throw cause;
  }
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
