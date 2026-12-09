import type { NextResponse } from "next/server";
import { passwordRequest } from "@/lib/bff/password";
import { respond } from "@/lib/bff/proxy";
import { env } from "@/lib/env";

export async function POST(request: Request): Promise<NextResponse> {
  return respond(async () => {
    if (env().ERWEB_DATABASE_URL.startsWith("pglite:")) {
      const { fixtureReset } = await import("@/lib/db/pglite-password");
      return fixtureReset(request);
    }
    return passwordRequest("reset", request);
  });
}
