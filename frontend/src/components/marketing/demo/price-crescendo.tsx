"use client";

import Link from "next/link";
import type { CSSProperties } from "react";

import { formatRecords, formatUsd } from "@/lib/pricing/calculator";
import { PRICING_CONFIG as CONFIG } from "@/lib/pricing/config";
import { usePricingEstimate } from "@/lib/pricing/estimate";

import { RollingFigure } from "../pricing/rolling-figure";
import { rulerPosition } from "../pricing/ruler";
import { ScenePlayback } from "../scene/scene-playback";
import "../scene/scene.css";

/** /pricing's calculator, opened on this record count (PricingCalculator reads it). */
export function pricingHref(records: number) {
  return `/pricing?records=${String(records)}#calculator`;
}

const TOP = CONFIG.tiers.at(-1)?.maxRecords ?? 0;

/**
 * The end of the home story: the records the visitor chose become a tier and
 * an estimate. Every figure is what /pricing's calculator says for the same
 * count, using the Rust estimate for yearly billing without the support add-on,
 * and this component does no arithmetic of its own. Above the largest tier
 * there is no list price, so it says so and offers a conversation instead.
 *
 * The sources are counted but never priced: connecting another source moves
 * the record count, and only the record count moves the price
 * (src/lib/pricing/README.md).
 *
 * Its normal styles are the settled picture. When it is first seen, the
 * marker travels the tier ruler to the total and the estimate rises in, once
 * (ScenePlayback, as /pricing's records figure does), with Replay; reduced
 * motion shows the settled picture.
 */
export function PriceCrescendo({ records, sources }: { records: number; sources: number }) {
  const { quote, error, preview } = usePricingEstimate({
    quote: { records, term: "yearly", support: false },
  });
  const priced = quote?.status === "priced" ? quote : null;
  const needsQuote = quote?.status === "contact-us" || quote?.status === "contact-sales";
  return (
    <figure className="story-price" data-testid="usage-price" data-status={quote?.status}>
      <div className="story-price-stage" id="usage-price-stage">
        <div className="story-price-ruler" aria-hidden="true">
          <ol>
            {CONFIG.tiers.map((tier) => (
              <li key={tier.id} data-on={priced?.tier.id === tier.id}>
                {tier.name}
              </li>
            ))}
          </ol>
          <span
            className="story-price-marker"
            style={{ "--p": rulerPosition(records) } as CSSProperties}
          />
        </div>
        <dl className="story-price-figures">
          <div>
            <dt>Records across your sources</dt>
            <dd data-testid="usage-price-records">{formatRecords(records)}</dd>
          </div>
          <div>
            <dt>Tier</dt>
            <dd data-testid="usage-tier">
              {priced?.tier.name ?? (needsQuote ? `Above ${formatRecords(TOP)}` : "—")}
            </dd>
          </div>
          <div className="story-price-estimate">
            <dt>Estimate</dt>
            <dd data-testid="usage-estimate">
              {priced ? (
                <>
                  <RollingFigure value={formatUsd(priced.options.yearly.perYearCents)} />
                  <small>a year, billed yearly</small>
                </>
              ) : needsQuote ? (
                "Talk to us"
              ) : error || preview ? (
                "Estimate unavailable"
              ) : (
                "Calculating…"
              )}
            </dd>
          </div>
        </dl>
      </div>
      <figcaption>
        <p>
          {sources === 1 ? "1 source" : `${String(sources)} sources`}, and none of them is a fee:
          connect another and its records join this total. The total alone sets the price.
        </p>
        <div className="story-price-actions">
          <Link
            href={pricingHref(records)}
            className="story-text-link"
            data-testid="usage-pricing-link"
          >
            See full pricing <span aria-hidden="true">→</span>
          </Link>
          {needsQuote && (
            <a href={CONFIG.SALES_URL} className="story-text-link">
              Talk to us <span aria-hidden="true">→</span>
            </a>
          )}
          <ScenePlayback target="usage-price-stage" label="Replay the price settling" />
        </div>
      </figcaption>
    </figure>
  );
}
