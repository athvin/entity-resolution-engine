/**
 * The public marketing surface: its routes and its canonical origin.
 *
 * No `server-only` import. `src/proxy.ts` spreads MARKETING_PUBLIC_PATHS (not
 * MARKETING_PATHS — the public list is the superset) into its PUBLIC_PATHS list
 * and runs on the edge runtime, so this module must stay free of node imports —
 * the same constraint `src/lib/auth/constants.ts` carries.
 *
 * Pure data by design. This file lives under `src/lib/**`, which is the only
 * tree the per-PR coverage floor measures, and coverage runs with Vitest's
 * `all` — so an uncovered function here spends the function budget. Presentation
 * data belongs in `src/components/marketing/content.ts` instead, outside the
 * glob. `tests/unit/site-routes.test.ts` keeps this file at full coverage.
 */

/**
 * Where the marketing site lives on the public internet.
 *
 * Hardcoded, deliberately, and NOT an environment variable:
 *
 * 1. A canonical URL is one value for the whole internet, forever — that is
 *    what "canonical" means. Making it per-environment is the bug, not the
 *    feature: a developer namespace must never advertise itself as canonical,
 *    which is what `robots.ts` uses ERWEB_PUBLIC_BASE_URL to detect.
 * 2. `metadataBase` is mandatory the moment a page declares a canonical tag or
 *    an OG image, and `next build` runs in the Docker image with no runtime
 *    environment at all (see frontend/Dockerfile). A build-time variable would
 *    bake whichever value happened to be set, and one image serves many
 *    hostnames.
 * 3. This is not a NEXT_PUBLIC_* workaround. That prefix is banned because it
 *    inlines a value into the client bundle (.semgrep.yml, no-next-public-env).
 *    Site metadata is rendered by server components into <head> and reaches the
 *    browser as HTML, never as JavaScript — so no public variable is needed and
 *    none should be added.
 */
export const CANONICAL_ORIGIN = "https://dupezero.com";

/**
 * Google Search Console's HTML-tag token, if that is how the site is verified.
 * Verifying the domain with a DNS record is better, because it covers every
 * hostname and needs no deploy; leave this null then. The token is public.
 */
export const GOOGLE_SITE_VERIFICATION: string | null = null;

/**
 * Every path on the marketing surface.
 *
 * Single source of truth for the two consumers that would otherwise drift:
 * `src/proxy.ts` (reachable without a session, via MARKETING_PUBLIC_PATHS
 * below) and `src/app/sitemap.ts` (what crawlers are told about).
 *
 * The header and footer link these separately (`site-links.ts` in
 * components/marketing). Adding a public path here makes it reachable and
 * indexed; add its navigation link explicitly as well.
 */
export const MARKETING_PATHS: readonly string[] = [
  "/",
  "/product",
  "/features/data-prep",
  "/features/matching",
  "/features/review",
  "/features/golden-records",
  "/solutions",
  "/solutions/roles/salesforce-admins",
  "/solutions/roles/revenue-operations",
  "/solutions/roles/marketing",
  "/solutions/roles/it-and-security",
  "/solutions/industries/technology",
  "/solutions/industries/nonprofit",
  "/solutions/industries/financial-services",
  "/solutions/industries/healthcare-and-life-sciences",
  "/solutions/industries/education",
  "/solutions/industries/real-estate",
  "/solutions/industries/manufacturing",
  "/integrations",
  "/security",
  "/pricing",
  "/faq",
  "/resources",
  "/resources/causes-of-salesforce-duplicates",
  "/resources/preparing-for-a-bulk-merge",
  "/resources/matching-rules-explained",
  "/blog",
  "/blog/how-to-find-and-remove-duplicate-records-in-salesforce",
  "/blog/how-to-merge-duplicate-contacts-and-accounts-in-salesforce",
  "/blog/salesforce-duplicate-rules-vs-deduplication-software",
  "/blog/how-to-clean-salesforce-data-before-a-crm-migration",
  "/blog/best-salesforce-duplicate-management-tools",
  "/blog/which-duplicates-should-a-person-decide",
  "/blog/estimating-what-duplicates-cost",
  "/blog/leads-contacts-and-the-person-in-between",
  "/blog/every-match-should-come-with-its-reasons",
  "/about",
  "/contact",
  "/docs",
  "/docs/api",
];

/**
 * Public but unlisted: reachable without a session, kept out of the sitemap,
 * and marked `noindex` by each page. The legal pages are written from the
 * product's verified data handling but have not been reviewed by counsel, so
 * they stay out of search until they are.
 */
export const MARKETING_UNLISTED_PATHS: readonly string[] = [
  "/legal/privacy",
  "/legal/terms",
  "/legal/cookies",
  "/legal/refunds",
];

/**
 * Paths the proxy must let through unauthenticated for the marketing surface to
 * work at all.
 *
 * `/robots.txt` and `/sitemap.xml` are the non-obvious entries. The proxy's
 * matcher excludes only `.svg|.png|.ico|.webp`, so a `.txt` or `.xml` response
 * is matched like any page — without these, every crawler gets a 307 to
 * `/login` and the site is unindexable. (A static `opengraph-image.png` needs no
 * entry; it ends in `.png`. A generated `opengraph-image.tsx` would, because
 * Next serves it extensionless — one of several reasons the image is a
 * committed file.)
 */
export const MARKETING_PUBLIC_PATHS: readonly string[] = [
  ...MARKETING_PATHS,
  ...MARKETING_UNLISTED_PATHS,
  "/robots.txt",
  "/sitemap.xml",
];

/**
 * Where the marketing CTA sends someone.
 *
 * Deliberately not a dashboard URL. This route is the signed-in dispatcher
 * (`src/app/app/page.tsx`): it resolves the viewer's first membership, or sends
 * a super admin to the registry, or falls back to `/login?error=no-workspace`.
 * Because it is NOT in PUBLIC_PATHS, a signed-out visitor is bounced by the
 * proxy's cookie check before that page's database query runs, and arrives back
 * here after login via `?next=`.
 *
 * The upshot is one CTA that is correct for both states without session-dependent
 * client JavaScript — no session fetch, no flash of the wrong
 * label.
 */
export const PORTAL_ENTRY_PATH = "/app";

/**
 * The way into a free account (#1632): the front door's signup intent (#1403),
 * where "Continue with Google" founds a workspace on the free plan. Like
 * PORTAL_ENTRY_PATH it is an app route, not a marketing page, so the static
 * marketing preview rewrites it to an absolute link
 * (scripts/build-marketing-preview.mjs) rather than let Next prefetch a route
 * the export deliberately leaves out.
 */
export const SIGNUP_ENTRY_PATH = "/login?intent=signup";

/** Absolute URL for a marketing path, for sitemap entries and JSON-LD. */
export function canonicalUrl(path: string): string {
  return new URL(path, CANONICAL_ORIGIN).toString();
}
