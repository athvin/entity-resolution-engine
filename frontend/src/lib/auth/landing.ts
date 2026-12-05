import "server-only";
import { eq } from "drizzle-orm";

import { db, schema } from "@/lib/db";

/**
 * Where a freshly signed-in person lands — ONE rule for every way in (#1399).
 *
 * Password login and Google sign-in must agree on this, or the same person
 * lands in two different places depending on which button they pressed. It
 * lived inline in `api/auth/login/route.ts` until the second caller arrived.
 *
 * The first membership (by org slug); a super admin with none falls back to
 * the first registered workspace, or the admin console on a fresh install;
 * anyone else with no membership gets the "no workspace" notice on /login.
 */
export const NO_WORKSPACE_LANDING = "/login?error=no-workspace";

export async function landingPath(user: { id: string; isSuperAdmin: boolean }): Promise<string> {
  const database = await db();
  const memberships = await database
    .select({ org: schema.orgMembers.org })
    .from(schema.orgMembers)
    .where(eq(schema.orgMembers.userId, user.id))
    .orderBy(schema.orgMembers.org)
    .limit(1);
  if (memberships[0]) return `/${memberships[0].org}`;
  if (user.isSuperAdmin) {
    const registered = await database.select().from(schema.orgsRegistry).limit(1);
    return registered[0] ? `/${registered[0].org}` : "/admin";
  }
  return NO_WORKSPACE_LANDING;
}
