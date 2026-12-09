import { eq } from "drizzle-orm";
import { NextResponse } from "next/server";
import { z } from "zod";

import { writeAudit } from "@/lib/bff/audit";
import { provisionSelfServe } from "@/lib/bff/provisioning";
import { BffFailure, requireIdentity, respond } from "@/lib/bff/proxy";
import { workspaceProvisioning } from "@/lib/bff/signup";
import { db, schema } from "@/lib/db";
import { env } from "@/lib/env";

/**
 * `POST /api/auth/signup/retry` — "Try again" after a failed self-serve
 * provisioning (#1402 step 4): the same steps for the SAME slug, each
 * idempotent. Only the founder, and only while the workspace is `failed`.
 */
const retrySchema = z.object({ org: z.string().min(1).max(128) });

export async function POST(request: Request): Promise<NextResponse> {
  return respond(async () => {
    if (!env().ERWEB_DATABASE_URL.startsWith("pglite:")) {
      const input: unknown = await request.json().catch(() => null);
      return workspaceProvisioning("retry", input);
    }
    const identity = await requireIdentity();
    const parsed = retrySchema.safeParse(await request.json().catch(() => null));
    if (!parsed.success) throw new BffFailure(422, "validation", "org is required");
    const database = await db();
    const rows = await database
      .select()
      .from(schema.orgsRegistry)
      .where(eq(schema.orgsRegistry.org, parsed.data.org))
      .limit(1);
    const registry = rows[0];
    if (
      !registry ||
      registry.provisionedByUser !== identity.user.id ||
      !registry.foundedBySubject
    ) {
      throw new BffFailure(404, "not_found", "no such workspace");
    }
    if (registry.provisionState !== "failed") {
      throw new BffFailure(409, "conflict", "that workspace is not waiting for a retry");
    }
    await database
      .update(schema.orgsRegistry)
      .set({ provisionState: "provisioning" })
      .where(eq(schema.orgsRegistry.org, registry.org));
    let state: "provisioning" | "failed" = "provisioning";
    try {
      await provisionSelfServe(identity, { org: registry.org, founderId: identity.user.id });
    } catch {
      state = "failed";
    }
    await writeAudit(identity, "org.self_serve_retry", { state }, registry.org);
    return NextResponse.json({ org: registry.org, state });
  });
}
