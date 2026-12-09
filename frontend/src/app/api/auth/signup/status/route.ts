import { cookies } from "next/headers";
import { NextResponse } from "next/server";

import { SESSION_COOKIE } from "@/lib/auth/session";
import { signupStatus } from "@/lib/auth/signup-status";
import { isBffError } from "@/lib/bff/errors";
import { BffFailure, requireIdentity, respond } from "@/lib/bff/proxy";
import { upstreamFetch } from "@/lib/bff/upstream";
import { env } from "@/lib/env";

/**
 * `GET /api/auth/signup/status?org=` — the real provisioning phase of the
 * founder's own workspace (#1402). Session-checked here, in the handler; only
 * the founder may read it.
 */
export async function GET(request: Request): Promise<NextResponse> {
  return respond(async () => {
    const org = new URL(request.url).searchParams.get("org");
    if (!env().ERWEB_DATABASE_URL.startsWith("pglite:")) {
      const session = (await cookies()).get(SESSION_COOKIE)?.value;
      const response = await upstreamFetch({
        path: "/internal/web/signup/status",
        method: "POST",
        authorization: session ? `Session ${session}` : null,
        json: { org },
      });
      const body: unknown = await response.json();
      if (!response.ok) {
        if (isBffError(body) && typeof body.message === "string") {
          throw new BffFailure(response.status, body.code, body.message);
        }
        throw new BffFailure(
          502,
          "internal",
          "the account service returned an unexpected response",
        );
      }
      return NextResponse.json(body, { headers: { "cache-control": "no-store" } });
    }
    const identity = await requireIdentity();
    if (!org) throw new BffFailure(422, "validation", "org is required");
    return NextResponse.json(await signupStatus(org, identity.user.id), {
      headers: { "cache-control": "no-store" },
    });
  });
}
