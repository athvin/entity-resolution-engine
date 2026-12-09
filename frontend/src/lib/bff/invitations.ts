import "server-only";
import { cookies } from "next/headers";
import { NextResponse } from "next/server";
import { z } from "zod";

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

/** Keep the newly issued session in the HTTP-only cookie at the public invitation URL. */
export async function invitationRequest(token: string, request?: Request): Promise<NextResponse> {
  const session = request ? (await cookies()).get(SESSION_COOKIE)?.value : undefined;
  const response = await upstreamFetch({
    path: request ? "/internal/web/invitations/accept" : "/internal/web/invitations/preview",
    method: "POST",
    authorization: session ? `Session ${session}` : null,
    json: request
      ? { token, input: ((await request.json().catch(() => null)) as unknown) ?? {} }
      : { token },
  });
  const body: unknown = await response.json();
  if (!response.ok) {
    if (isBffError(body) && typeof body.message === "string")
      throw new BffFailure(response.status, body.code, body.message);
    throw new BffFailure(502, "internal", "the account service returned an unexpected response");
  }
  const options = { status: response.status, headers: { "cache-control": "no-store" } };
  if (!request) return NextResponse.json(body, options);
  const { session_token, ...result } = accepted.parse(body);
  const output = NextResponse.json(result, options);
  if (session_token) output.cookies.set(SESSION_COOKIE, session_token, sessionCookieOptions());
  return output;
}
