import { MARKETING_PUBLIC_PATHS } from "@/lib/site/routes";

/**
 * A self-serve workspace's slug (#1402): the org name in every URL
 * (`dupezero.com/<slug>/…`) and at er-server.
 *
 * Pure, and free of server imports, so the /welcome form can preview the same
 * slug the server will use.
 */

/**
 * Words a workspace may never be called: every top-level route this app serves
 * (a workspace named `login` would shadow nothing — Next routes the static
 * segment first — but it could never be reached), plus the marketing surface,
 * derived from its own route list so a new page is reserved the day it ships.
 */
const APP_ROUTES = [
  "admin",
  "api",
  "app",
  "app-api",
  "app-assets",
  "auth",
  "docs",
  "invite",
  "join",
  "login",
  "logout",
  "reset",
  "settings",
  "signup",
  "v1",
  "welcome",
  "widget",
  "www",
  "dupezero",
  "support",
  "help",
  "status",
];

export const RESERVED_SLUGS: ReadonlySet<string> = new Set([
  ...APP_ROUTES,
  ...MARKETING_PUBLIC_PATHS.map((path) => path.split("/")[1] ?? "").filter(
    (segment) => segment && /^[a-z0-9-]+$/.test(segment),
  ),
]);

const MAX_SLUG = 48;

/** Lowercase ASCII and hyphens, from a display name; "" when nothing survives. */
export function slugFor(displayName: string): string {
  return displayName
    .normalize("NFKD")
    .replace(/[̀-ͯ]/g, "")
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, MAX_SLUG)
    .replace(/-+$/g, "");
}

/** A slug the server accepts as-is: the shape `slugFor` produces, and not reserved. */
export function isUsableSlug(slug: string): boolean {
  return (
    slug.length >= 2 &&
    slug.length <= MAX_SLUG &&
    /^[a-z0-9]+(?:-[a-z0-9]+)*$/.test(slug) &&
    !RESERVED_SLUGS.has(slug)
  );
}
