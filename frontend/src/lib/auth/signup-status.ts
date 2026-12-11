import "server-only";
import { count, eq } from "drizzle-orm";

import { operatorFetch } from "@/lib/bff/admin";
import { BffFailure } from "@/lib/bff/proxy";
import { db, schema } from "@/lib/db";
import type { components } from "@/lib/api/schema";

/**
 * Where a self-serve workspace's provisioning really is (#1402 step 3).
 *
 * Each phase is read from the system that owns it, never inferred from time:
 * the /welcome scene moves forward only on these (the motion rule that bans
 * progress filled in between polls), so a phase must mean the thing it names.
 */
export const PHASES = [
  "registered",
  "provisioning",
  "config_ready",
  "dataset_ready",
  "keys_ready",
  "active",
] as const;

export type Phase = (typeof PHASES)[number];

export interface SignupStatus {
  org: string;
  /** The furthest phase reached, in order; every earlier one is done too. */
  phase: Phase;
  failed: boolean;
}

type OrgRow = components["schemas"]["OrgView"];

export async function signupStatus(org: string, userId: string): Promise<SignupStatus> {
  const database = await db();
  const rows = await database
    .select()
    .from(schema.orgsRegistry)
    .where(eq(schema.orgsRegistry.org, org))
    .limit(1);
  const registry = rows[0];
  // Only the founder may watch their own workspace come up; anyone else, and
  // any org that is not a self-serve one, is the same 404.
  if (!registry || registry.provisionedByUser !== userId || !registry.foundedBySubject) {
    throw new BffFailure(404, "not_found", "no such workspace");
  }
  const failed = registry.provisionState === "failed";
  const actor = { user: { email: "signup-status" } };

  let upstream: OrgRow | null = null;
  try {
    upstream = await operatorFetch(actor, `/v1/orgs/${org}`);
  } catch (error) {
    if (!(error instanceof BffFailure && error.status === 404)) throw error;
  }
  if (!upstream) return { org, phase: "registered", failed };
  if (upstream.state === "failed") return { org, phase: "provisioning", failed: true };
  if (upstream.active_config_version == null) return { org, phase: "provisioning", failed };

  const list = await operatorFetch(actor, `/v1/orgs/${org}/datasets`).catch(() => []);
  if (!list.some((dataset) => dataset.name === "default")) {
    return { org, phase: "config_ready", failed };
  }
  const [sealed] = await database
    .select({ n: count() })
    .from(schema.orgCredentials)
    .where(eq(schema.orgCredentials.org, org));
  if ((sealed?.n ?? 0) < 3) return { org, phase: "dataset_ready", failed };
  if (upstream.state !== "active" || registry.provisionState !== "ready") {
    return { org, phase: "keys_ready", failed };
  }
  return { org, phase: "active", failed: false };
}
