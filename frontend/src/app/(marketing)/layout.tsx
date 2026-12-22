import type { Metadata } from "next";
import "@/components/marketing/story.css";

import { SiteAnalytics } from "@/components/marketing/site-analytics";
import { MarketingFooter } from "@/components/marketing/marketing-footer";
import { MarketingHeader } from "@/components/marketing/marketing-header";
import { CANONICAL_ORIGIN, GOOGLE_SITE_VERIFICATION } from "@/lib/site/routes";

/**
 * The public marketing surface.
 *
 * A server component with no `"use client"`, and it must stay that way — the
 * whole point of this route group is a page that prerenders to static HTML.
 * It renders no app shell: `AppShell` is mounted only by
 * `(tenant)/[org]/layout.tsx` and `AdminShell` only by `(admin)/admin`, so a
 * sibling route group inherits neither.
 *
 * `metadataBase` is mandatory the moment a page declares a canonical tag or an
 * OG image — a relative URL in a metadata field is a build error without it.
 * It comes from a hardcoded constant rather than an environment variable; the
 * reasoning is in `src/lib/site/routes.ts`, and the short version is that a
 * canonical origin is one value for the whole internet by definition, while
 * `next build` runs with no runtime environment and one image serves many
 * hostnames.
 */
export const metadata: Metadata = {
  metadataBase: new URL(CANONICAL_ORIGIN),
  openGraph: {
    type: "website",
    siteName: "DupeZero",
    locale: "en_US",
    url: "/",
  },
  twitter: { card: "summary_large_image" },
  ...(GOOGLE_SITE_VERIFICATION ? { verification: { google: GOOGLE_SITE_VERIFICATION } } : {}),
};

export default function MarketingLayout({ children }: { children: React.ReactNode }) {
  return (
    <div className="marketing-site dark bg-background flex min-h-dvh flex-col">
      <a
        href="#marketing-main"
        className="focus:bg-background sr-only focus:not-sr-only focus:fixed focus:top-2 focus:left-2 focus:z-50 focus:px-4 focus:py-3 focus:underline"
      >
        Skip to main content
      </a>
      <MarketingHeader />
      {process.env.ERWEB_STATIC_PREVIEW !== "1" && <SiteAnalytics />}
      <main id="marketing-main" tabIndex={-1} className="flex-1 scroll-mt-16">
        {children}
      </main>
      <MarketingFooter />
    </div>
  );
}
