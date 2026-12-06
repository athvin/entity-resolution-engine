import Link from "next/link";

import { PRICING } from "@/components/marketing/content";
import { Button } from "@/components/ui/button";
import { formatRecords } from "@/lib/pricing/calculator";
import { PRICING_CONFIG } from "@/lib/pricing/config";
import { SIGNUP_ENTRY_PATH } from "@/lib/site/routes";

/**
 * The free account, said plainly before any price (#1632): an account costs
 * nothing, and the free plan holds up to `FREE_PLAN_RECORDS` records with no
 * card. The figure comes from the config, which a unit test holds equal to
 * er-server's own `FREE_PLAN_RECORDS`, so the page cannot promise a cap the
 * server does not enforce. "Start free" is the front door's signup intent
 * (`SIGNUP_ENTRY_PATH`).
 */
export function FreeAccountLine() {
  const records = formatRecords(PRICING_CONFIG.FREE_PLAN_RECORDS);
  return (
    <section
      className="pricing-free"
      aria-labelledby="pricing-free-title"
      data-testid="pricing-free-line"
    >
      <div>
        <p className="story-eyebrow">{PRICING.free.eyebrow}</p>
        <h2 id="pricing-free-title">{PRICING.free.heading(records)}</h2>
        <p className="story-muted">{PRICING.free.body(records)}</p>
      </div>
      <Button asChild size="lg">
        <Link href={SIGNUP_ENTRY_PATH} data-testid="pricing-start-free">
          {PRICING.free.cta}
        </Link>
      </Button>
    </section>
  );
}
