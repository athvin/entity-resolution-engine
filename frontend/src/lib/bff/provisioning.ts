import "server-only";
import { and, count, eq } from "drizzle-orm";

import { db, schema } from "@/lib/db";
import type { components } from "@/lib/api/schema";
import { mintServiceKeys, operatorFetch, type OperatorActor } from "./admin";
import { recordOnboarding } from "./onboarding";
import { BffFailure } from "./proxy";

/**
 * Creating a workspace (a tenant) — ONE path for the operator console and for
 * self-serve signup (#1402).
 *
 * The console used to do these steps inline in `api/admin/orgs`; signup needs
 * the same ones, and two copies of "provision a tenant" would drift apart in
 * exactly the step that matters (the sealed service keys the BFF signs in
 * with). The operator route's behaviour is unchanged: it calls `provisionOrg`.
 */

export interface ProvisionOut {
  name: string;
  state: string;
  tenant?: string;
  job_id?: string;
  admin_key?: string;
  admin_key_id?: string;
}

type ProvisionCreated =
  | components["schemas"]["OrgAlreadyProvisioned"]
  | components["schemas"]["OrgProvisioned"]
  | components["schemas"]["OrgCreated"];

function createdJobId(created: ProvisionCreated): string | null {
  return "job_id" in created ? (created.job_id ?? null) : null;
}

function provisionResult(created: ProvisionCreated): ProvisionOut {
  const jobId = createdJobId(created);
  return {
    name: created.name,
    state: "state" in created ? created.state : "active",
    ...("tenant" in created && created.tenant ? { tenant: created.tenant } : {}),
    ...(jobId ? { job_id: jobId } : {}),
    ...("admin_key" in created
      ? { admin_key: created.admin_key, admin_key_id: created.admin_key_id }
      : {}),
  };
}

/**
 * er-server `POST /v1/orgs` (auto-provisioning from the deployment's profile),
 * then the BFF's three sealed service keys, then the registry row. The
 * tenant's one-time admin key passes through to the caller and is never stored.
 */
export async function provisionOrg(
  actor: OperatorActor,
  input: { org: string; displayName: string; provisionedByUser: string },
): Promise<ProvisionOut> {
  const created = await operatorFetch(actor, "/v1/orgs", {
    method: "POST",
    body: { name: input.org },
  });
  await mintServiceKeys(actor, input.org);
  const database = await db();
  await database
    .insert(schema.orgsRegistry)
    .values({
      org: input.org,
      displayName: input.displayName,
      provisionedByUser: input.provisionedByUser,
      provisionJobId: createdJobId(created),
    })
    .onConflictDoUpdate({
      target: schema.orgsRegistry.org,
      set: { provisionJobId: createdJobId(created) },
    });
  return provisionResult(created);
}

async function orgExists(actor: OperatorActor, org: string): Promise<boolean> {
  try {
    await operatorFetch(actor, `/v1/orgs/${org}`);
    return true;
  } catch (error) {
    if (error instanceof BffFailure && error.status === 404) return false;
    throw error;
  }
}

/**
 * The founder's choice at /welcome, as recorded on their registry row — the
 * `entity_type` er-server provisions the workspace's default dataset as
 * (#1721). Read from the row rather than passed in, so "Try again" asks for
 * exactly what the first attempt did. `undefined` (an operator-provisioned
 * row, which records none) leaves the body as it always was: er-server's
 * default, `person`.
 */
async function foundedEntityType(org: string): Promise<"person" | "account" | undefined> {
  const database = await db();
  const [row] = await database
    .select({ entityType: schema.orgsRegistry.foundedEntityType })
    .from(schema.orgsRegistry)
    .where(eq(schema.orgsRegistry.org, org))
    .limit(1);
  const chosen = row?.entityType;
  return chosen === "person" || chosen === "account" ? chosen : undefined;
}

/**
 * A self-serve workspace's provisioning, every step idempotent, so the first
 * attempt and every "Try again" run the same code (#1402 step 4):
 *
 *   1. the org at er-server, created only if it does not exist yet, as the
 *      kind of data the founder chose (people or accounts);
 *   2. the sealed service keys, minted only if any role is missing;
 *   3. the founder's admin membership — only now, so no membership can ever
 *      point at an org that does not exist — and, with it, the founder's
 *      first-run state (#1404), so their first landing offers the founder tour;
 *   4. the free plan, `PATCH /v1/orgs/{org}/allowance {"plan":"free"}`; the
 *      server owns the number (200 records, no buffer — #1651).
 *
 * Any failure marks the registry row `failed` and rethrows; the founder keeps
 * their account and session, and "Try again" resumes from the top.
 */
export async function provisionSelfServe(
  actor: OperatorActor,
  input: { org: string; founderId: string },
): Promise<void> {
  const database = await db();
  try {
    if (!(await orgExists(actor, input.org))) {
      const entityType = await foundedEntityType(input.org);
      const created = await operatorFetch(actor, "/v1/orgs", {
        method: "POST",
        body: entityType ? { name: input.org, entity_type: entityType } : { name: input.org },
      });
      await database
        .update(schema.orgsRegistry)
        .set({ provisionJobId: createdJobId(created) })
        .where(eq(schema.orgsRegistry.org, input.org));
    }
    const [sealed] = await database
      .select({ n: count() })
      .from(schema.orgCredentials)
      .where(eq(schema.orgCredentials.org, input.org));
    if ((sealed?.n ?? 0) < 3) await mintServiceKeys(actor, input.org);
    await database
      .insert(schema.orgMembers)
      .values({ userId: input.founderId, org: input.org, role: "admin", addedBy: actor.user.email })
      .onConflictDoNothing();
    await recordOnboarding(database, { userId: input.founderId, org: input.org, kind: "founder" });
    await operatorFetch(actor, `/v1/orgs/${input.org}/allowance`, {
      method: "PATCH",
      body: { plan: "free" },
    });
    await database
      .update(schema.orgsRegistry)
      .set({ provisionState: "ready" })
      .where(eq(schema.orgsRegistry.org, input.org));
  } catch (error) {
    await database
      .update(schema.orgsRegistry)
      .set({ provisionState: "failed" })
      .where(and(eq(schema.orgsRegistry.org, input.org)));
    throw error;
  }
}
