import { inArray } from "drizzle-orm";
import { NextResponse } from "next/server";
import { z } from "zod";

import { operatorFetch, requireSuperAdmin, writeAudit } from "@/lib/bff/admin";
import { provisionOrg } from "@/lib/bff/provisioning";
import { BffFailure, respond } from "@/lib/bff/proxy";
import { db, schema } from "@/lib/db";

interface OrgRow {
  name: string;
  state: string;
  active_config_version: number | null;
  created_at: string;
}

export async function GET(): Promise<NextResponse> {
  return respond(async () => {
    const identity = await requireSuperAdmin();
    const orgs = await operatorFetch<OrgRow[]>(identity, "/v1/orgs");
    const database = await db();
    const names = orgs.map((org) => org.name);
    const registry = names.length
      ? await database
          .select()
          .from(schema.orgsRegistry)
          .where(inArray(schema.orgsRegistry.org, names))
      : [];
    const credentials = names.length
      ? await database
          .select({ org: schema.orgCredentials.org })
          .from(schema.orgCredentials)
          .where(inArray(schema.orgCredentials.org, names))
      : [];
    const registered = new Map(registry.map((row) => [row.org, row]));
    const vaulted = new Set(credentials.map((row) => row.org));
    return NextResponse.json(
      orgs.map((org) => ({
        ...org,
        display_name: registered.get(org.name)?.displayName ?? org.name,
        registered: registered.has(org.name),
        has_credentials: vaulted.has(org.name),
      })),
    );
  });
}

const provisionSchema = z.object({
  name: z
    .string()
    .min(1)
    .max(128)
    .regex(/^[a-z0-9][a-z0-9_-]*$/, "lowercase letters, digits, - and _ only"),
  display_name: z.string().min(1).max(200).optional(),
});

export async function POST(request: Request): Promise<NextResponse> {
  return respond(async () => {
    const identity = await requireSuperAdmin();
    const parsed = provisionSchema.safeParse(await request.json().catch(() => null));
    if (!parsed.success) {
      throw new BffFailure(422, "validation", parsed.error.issues[0]?.message ?? "invalid name");
    }
    const { name, display_name } = parsed.data;

    // The shared helper (#1402): er-server, the sealed service keys, the
    // registry row — the same steps self-serve signup takes.
    const created = await provisionOrg(identity, {
      org: name,
      displayName: display_name ?? name,
      provisionedByUser: identity.user.id,
    });
    await writeAudit(identity, "org.provision", { job_id: created.job_id ?? null }, name);

    return NextResponse.json(created, { status: 201 });
  });
}
