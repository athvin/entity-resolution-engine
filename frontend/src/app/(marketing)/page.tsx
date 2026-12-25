import type { Metadata } from "next";
import Link from "next/link";

import { ClosingCta } from "@/components/marketing/cta";
import { Faq } from "@/components/marketing/faq";
import { Hero } from "@/components/marketing/hero";
import { InteractiveStory } from "@/components/marketing/interactive-story";
import { StoryChapters } from "@/components/marketing/story-chapters";
import { StructuredData } from "@/components/marketing/structured-data";
import { COMPANY_DESCRIPTION, HERO } from "@/components/marketing/content";
import { SHARE_IMAGE } from "@/components/marketing/seo";
import { MarketingCut } from "@/components/marketing/cut";

/**
 * `force-static`, not `ensureStatic`.
 *
 * Next 16.4's `ensureStatic` export is the natural way to *assert* that a route
 * must stay static, but it only works with `cacheComponents` enabled and the
 * **build fails** without it — `next.config.ts` does not set it. The legacy
 * segment config is what applies here.
 *
 * This is more than a hint. `force-static` makes `cookies()`, `headers()` and
 * `useSearchParams()` return empty values, which turns "this page has no
 * dynamic data" from an intention into a structural property: a future edit
 * that reaches for the session cannot silently make the landing page
 * server-rendered per request.
 */
export const dynamic = "force-static";

/**
 * `title.absolute` escapes the root layout's `%s · DupeZero` template. The
 * landing page's title is the positioning sentence and has to be the whole of
 * it — "Home · DupeZero" would waste the one line a search result shows.
 */
export const metadata: Metadata = {
  title: { absolute: HERO.title },
  description: HERO.subhead,
  alternates: { canonical: "/" },
  openGraph: { title: HERO.title, description: HERO.subhead, url: "/", images: [SHARE_IMAGE] },
  twitter: {
    card: "summary_large_image",
    title: HERO.title,
    description: HERO.subhead,
    images: [{ url: SHARE_IMAGE.url, alt: SHARE_IMAGE.alt }],
  },
};

/** The page inside its cut: see cut.tsx. */
export default function LandingPage() {
  return (
    <MarketingCut>
      <LandingPageContent />
    </MarketingCut>
  );
}

function LandingPageContent() {
  return (
    <div className="marketing-story">
      <StructuredData />
      <Hero />
      <InteractiveStory />
      <section id="questions" className="story-close" aria-label="Evidence and questions">
        <div className="story-close-intro">
          <p className="story-eyebrow">08 / Built to be explained</p>
          <h2>
            A record you can trace.
            <br />A decision you can check.
          </h2>
          <p>
            Keep the source behind every surviving value. Inspect the comparisons behind a match.
            Change a decision without losing its history.
          </p>
        </div>
        <div className="story-close-intro story-close-salesforce">
          <h2>Find and resolve duplicate Salesforce records.</h2>
          <p>
            {COMPANY_DESCRIPTION} Start with{" "}
            <Link href="/solutions/roles/salesforce-admins" className="article-link">
              Salesforce duplicate management
            </Link>
            , or see each part:{" "}
            <Link href="/features/data-prep" className="article-link">
              data prep
            </Link>
            ,{" "}
            <Link href="/features/matching" className="article-link">
              matching
            </Link>{" "}
            and{" "}
            <Link href="/features/golden-records" className="article-link">
              golden records
            </Link>
            .
          </p>
        </div>
        <Faq />
        <ClosingCta />
      </section>
      <StoryChapters />
    </div>
  );
}
