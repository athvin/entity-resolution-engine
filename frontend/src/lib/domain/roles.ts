import type { OrgRole } from "@/lib/auth/types";

/**
 * The order of a workspace's roles: what a role may do includes everything
 * the roles below it may. The BFF's guards (`requireOrgAccess` and friends in
 * `src/lib/bff/proxy.ts`) rank by this, and so does anything in the browser
 * that has to agree with them, the member tour's per-role steps (#1407) among
 * them. One definition, so the two can never disagree.
 */
export const ROLE_RANK: Readonly<Record<OrgRole, number>> = { viewer: 0, steward: 1, admin: 2 };

const ROLES: readonly OrgRole[] = ["viewer", "steward", "admin"];

/** Every role at or above `minimum`, lowest first. */
export function rolesAtLeast(minimum: OrgRole): readonly OrgRole[] {
  return ROLES.filter((role) => ROLE_RANK[role] >= ROLE_RANK[minimum]);
}
