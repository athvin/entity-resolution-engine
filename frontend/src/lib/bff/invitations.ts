import "server-only";
import { cookies } from "next/headers";
import { NextResponse } from "next/server";
import { z } from "zod";

import { PENDING_IDENTITY_COOKIE, pendingIdentityCookieOptions } from "@/lib/auth/pending-identity";
import { SESSION_COOKIE, sessionCookieOptions } from "@/lib/auth/session";
import { isBffError } from "./errors";
import { BffFailure } from "./proxy";
import { upstreamFetch } from "./upstream";

const accepted = z.object({
  user_id: z.string(),
  org: z.string(),
  created_account: z.boolean(),
  session_token: z.string().nullable(),
});

const offer = z.object({
  invite_id: z.string(),
  org: z.string(),
  org_name: z.string(),
  role: z.enum(["viewer", "steward", "admin"]),
  invited_by: z.string(),
  expires_at: z.string(),
});
const screen = z.union([
  z.object({
    email: z.string(),
    name: z.string().nullable(),
    can_found: z.boolean(),
    live: z.array(offer),
    expired: z.array(offer),
  }),
  z.object({
    redirect: z.enum(["/login?error=sso_no_access", "/login?error=sso_state", "/join"]),
  }),
]);
const joined = z.object({
  ok: z.literal(true),
  redirect: z.string(),
  session_token: z.string(),
});

async function accountRequest(
  operation: "preview" | "accept" | "offers" | "join",
  json: unknown,
  authorization: string | null = null,
): Promise<{ body: unknown; status: number }> {
  const response = await upstreamFetch({
    path: `/internal/web/invitations/${operation}`,
    method: "POST",
    authorization,
    json,
  });
  const body: unknown = await response.json();
  if (!response.ok) {
    if (isBffError(body) && typeof body.message === "string")
      throw new BffFailure(response.status, body.code, body.message);
    throw new BffFailure(502, "internal", "the account service returned an unexpected response");
  }
  return { body, status: response.status };
}

/** Keep the newly issued session in the HTTP-only cookie at the public invitation URL. */
export async function invitationRequest(token: string, request?: Request): Promise<NextResponse> {
  const session = request ? (await cookies()).get(SESSION_COOKIE)?.value : undefined;
  const input: unknown = request ? await request.json().catch(() => null) : null;
  const { body, status } = await accountRequest(
    request ? "accept" : "preview",
    request ? { token, input: input ?? {} } : { token },
    session ? `Session ${session}` : null,
  );
  const options = { status, headers: { "cache-control": "no-store" } };
  if (!request) return NextResponse.json(body, options);
  const { session_token, ...result } = accepted.parse(body);
  const output = NextResponse.json(result, options);
  if (session_token) output.cookies.set(SESSION_COOKIE, session_token, sessionCookieOptions());
  return output;
}

async function pendingCookie(): Promise<string | undefined> {
  return (await cookies()).get(PENDING_IDENTITY_COOKIE)?.value;
}

export async function invitationScreen(welcome: boolean): Promise<z.infer<typeof screen>> {
  try {
    const { body } = await accountRequest("offers", { pending: await pendingCookie(), welcome });
    return screen.parse(body);
  } catch (error) {
    if (error instanceof BffFailure && error.status === 401)
      return { redirect: "/login?error=sso_state" };
    throw error;
  }
}

export async function joinWithProvider(request: Request): Promise<NextResponse> {
  const input: unknown = await request.json().catch(() => null);
  const { body } = await accountRequest("join", { pending: await pendingCookie(), input });
  const { session_token, ...publicBody } = joined.parse(body);
  const response = NextResponse.json(publicBody, { headers: { "cache-control": "no-store" } });
  response.cookies.set(SESSION_COOKIE, session_token, sessionCookieOptions());
  response.cookies.set(PENDING_IDENTITY_COOKIE, "", pendingIdentityCookieOptions(0));
  return response;
}
