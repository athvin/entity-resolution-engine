import type { Metadata } from "next";

import { PRICING } from "@/components/marketing/content";
import {
  Breadcrumbs,
  JsonLd,
  LastUpdated,
  ORGANIZATION_ID,
  PAGE_UPDATED,
  SHARE_IMAGE,
  SOFTWARE_ID,
} from "@/components/marketing/seo";
import { PRICING_CONFIG } from "@/lib/pricing/config";
import { canonicalUrl } from "@/lib/site/routes";
import { PricingCalculator } from "@/components/marketing/pricing/pricing-calculator";
import { FreeAccountLine } from "@/components/marketing/pricing/free-account";
import { RecordsPool } from "@/components/marketing/pricing/records-pool";
import "@/components/marketing/pricing/pricing.css";
import { MarketingCut } from "@/components/marketing/cut";

/** Static like every marketing page: the calculator runs entirely in the browser. */
export const dynamic = "force-static";

export const metadata: Metadata = {
  title: "Pricing",
  description: PRICING.metaDescription,
  alternates: { canonical: "/pricing" },
  openGraph: {
    title: "DupeZero pricing",
    description: PRICING.metaDescription,
    url: "/pricing",
    images: [SHARE_IMAGE],
  },
  twitter: {
    card: "summary_large_image",
    title: "DupeZero pricing",
    description: PRICING.metaDescription,
    images: [{ url: SHARE_IMAGE.url, alt: SHARE_IMAGE.alt }],
  },
};

/**
 * The annual list prices the page shows, free plan first (#1632), in dollars.
 * Built from PRICING_CONFIG, so the offer cannot drift from the page.
 */
const annual = [0, ...PRICING_CONFIG.tiers.map((t) => t.annualCents / 100)];

/** The page inside its cut: see cut.tsx. */
export default function PricingPage() {
  return (
    <MarketingCut>
      <PricingPageContent />
    </MarketingCut>
  );
}

function PricingPageContent() {
  return (
    <div className="pricing-page" data-testid="pricing-page">
      <Breadcrumbs path="/pricing" label="Pricing" />
      <JsonLd
        data={{
          "@type": "SoftwareApplication",
          "@id": SOFTWARE_ID,
          name: "DupeZero",
          applicationCategory: "BusinessApplication",
          operatingSystem: "Web",
          url: canonicalUrl("/pricing"),
          publisher: { "@id": ORGANIZATION_ID },
          offers: {
            "@type": "AggregateOffer",
            priceCurrency: PRICING_CONFIG.currency,
            lowPrice: Math.min(...annual),
            highPrice: Math.max(...annual),
            offerCount: annual.length,
            url: canonicalUrl("/pricing"),
          },
        }}
      />
      <header className="pricing-intro">
        <p className="story-eyebrow">{PRICING.eyebrow}</p>
        <h1>{PRICING.heading}</h1>
        <p className="story-muted">{PRICING.intro}</p>
        <LastUpdated iso={PAGE_UPDATED["/pricing"] ?? ""} />
      </header>
      <FreeAccountLine />
      <RecordsPool />
      <PricingCalculator />
    </div>
  );
}
