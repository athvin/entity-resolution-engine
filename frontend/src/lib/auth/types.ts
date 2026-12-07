/** Shared identity shapes; importable from client and server code alike. */

export interface SessionUser {
  id: string;
  email: string;
  displayName: string;
  isSuperAdmin: boolean;
  /** Why this user is a super admin: `manual` (granted by hand, never revoked
   * automatically) or `google_domain` (the staff rule, #1401, re-checked on
   * every Google sign-in). Null when they are not one. */
  superAdminSource?: "manual" | "google_domain" | null | undefined;
}

export type OrgRole = "viewer" | "steward" | "admin";

export interface Membership {
  org: string;
  role: OrgRole;
}
