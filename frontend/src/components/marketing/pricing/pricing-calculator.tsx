"use client";

import { useEffect, useId, useMemo, useState } from "react";
import Link from "next/link";

import { DocumentLink } from "@/components/document-link";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
  formatRecords,
  formatUsd,
  GRID_METRIC_LABELS,
  parseRecords,
  RECORDS_ERROR_MESSAGES,
  recordsToSlider,
  sliderToRecords,
  TERM_LABELS,
  TERMS,
  type Calculation,
  type GridMetric,
  type OptionResult,
  type Term,
} from "@/lib/pricing/calculator";
import { DEMO_PATH } from "@/components/marketing/site-links";
import { PRICING_CONFIG as CONFIG } from "@/lib/pricing/config";
import { publishedGrid, usePricingEstimate } from "@/lib/pricing/estimate";
import { SIGNUP_ENTRY_PATH } from "@/lib/site/routes";

import { RollingFigure } from "./rolling-figure";
import { SavingsCalculator, useSavingsFields } from "./savings-calculator";

/**
 * The pricing calculator. Renders what `@/lib/pricing/calculator` returns and
 * does no pricing arithmetic of its own; every figure, rate and URL comes from
 * `@/lib/pricing/config`. Nothing is stored and nothing leaves the page.
 */

const GRID_METRICS = Object.keys(GRID_METRIC_LABELS) as GridMetric[];
const pct = (bp: number) => `${String(bp / 100)}%`;

/** A segmented control: native radios, so arrow keys and labels come for free. */
function Segmented<T extends string>({
  legend,
  name,
  options,
  value,
  onChange,
}: {
  legend: string;
  name: string;
  options: readonly { value: T; label: string }[];
  value: T;
  onChange: (value: T) => void;
}) {
  return (
    <fieldset className="pricing-field">
      <legend className="pricing-label">{legend}</legend>
      <div className="pricing-segmented">
        {options.map((o) => (
          <label key={o.value} data-checked={o.value === value}>
            <input
              type="radio"
              name={name}
              value={o.value}
              checked={o.value === value}
              onChange={() => {
                onChange(o.value);
              }}
            />
            <span>{o.label}</span>
          </label>
        ))}
      </div>
    </fieldset>
  );
}

function OptionFacts({ option }: { option: OptionResult }) {
  const savings = option.term === "monthly" ? "—" : `${String(option.savingsPct)}%`;
  return (
    <dl className="pricing-facts">
      <div>
        <dt>{GRID_METRIC_LABELS.dueAtSignup}</dt>
        <dd>
          <RollingFigure value={formatUsd(option.dueAtSignupCents)} />
        </dd>
      </div>
      <div>
        <dt>Cost per year</dt>
        <dd>
          <RollingFigure value={formatUsd(option.perYearCents)} />
        </dd>
      </div>
      <div>
        <dt>Cost per month</dt>
        <dd>
          <RollingFigure value={formatUsd(option.perMonthCents)} />
        </dd>
      </div>
      <div>
        <dt>{option.term === "monthly" ? "Total for 12 months" : "Total for the term"}</dt>
        <dd>
          <RollingFigure value={formatUsd(option.totalCents)} />
        </dd>
      </div>
      <div>
        <dt>Savings vs monthly</dt>
        <dd>
          <RollingFigure value={savings} />
        </dd>
      </div>
    </dl>
  );
}

/** What the selected option includes, in words. */
function optionNote(option: OptionResult): string {
  const onboarding =
    option.onboarding === "charged"
      ? `Onboarding ${formatUsd(option.onboardingCents)} once, when the paid plan starts.`
      : "Onboarding free.";
  const support =
    option.support === "included"
      ? "Support included."
      : option.support === "added"
        ? "Support added."
        : "Support not added.";
  const billing =
    option.billing === "monthly"
      ? "Billed monthly."
      : `Paid upfront for ${String(option.months / 12)} year${option.months > 12 ? "s" : ""}.`;
  return `${billing} ${onboarding} ${support}`;
}

/** At or under the free plan's records: no price, no card, and the way in. */
function FreePanel({ capRecords }: { capRecords: number }) {
  return (
    <div className="pricing-contact" data-testid="pricing-free">
      <p className="pricing-tier-name" data-testid="pricing-tier">
        Free
      </p>
      <p className="story-muted">
        Up to {formatRecords(capRecords)} records at no cost, with no card. Create an account to
        start.
      </p>
      <Button asChild className="mt-4">
        <Link href={SIGNUP_ENTRY_PATH}>Start free</Link>
      </Button>
    </div>
  );
}

function ContactPanel({ title, body }: { title: string; body: string }) {
  return (
    <div className="pricing-contact" data-testid="pricing-contact">
      <p className="pricing-tier-name">{title}</p>
      <p className="story-muted">{body}</p>
      <Button asChild variant="outline" className="mt-4">
        <a href={CONFIG.SALES_URL}>Talk to sales</a>
      </Button>
    </div>
  );
}

function liveSummary(result: Calculation | null): string {
  if (!result) return "Enter a record count to see pricing.";
  if (result.status === "contact-sales") {
    return `Above ${formatRecords(CONFIG.MAX_ESTIMATE_RECORDS)} records: contact sales.`;
  }
  if (result.status === "contact-us") return "Contact us for pricing at this record count.";
  if (result.status === "free") {
    return `Free: up to ${formatRecords(result.capRecords)} records, no card.`;
  }
  const o = result.options[result.selected];
  return `${result.tier.name}, ${TERM_LABELS[result.selected]}: ${formatUsd(
    o.perYearCents,
  )} per year, ${formatUsd(o.dueAtSignupCents)} as the first payment.`;
}

export function PricingCalculator() {
  const id = useId();
  const [text, setText] = useState(formatRecords(CONFIG.DEFAULT_RECORDS));
  const [records, setRecords] = useState(CONFIG.DEFAULT_RECORDS);
  const [term, setTerm] = useState<Term>("yearly");
  const [support, setSupport] = useState(false);
  const [metric, setMetric] = useState<GridMetric>("perYear");

  // Opened from home's price (`/pricing?records=<n>#calculator`): start on the
  // visitor's count. Read in the browser, after hydration, because the page is
  // force-static and has no request to read it from; a value that is not a
  // count leaves the default.
  useEffect(() => {
    const opened = new URLSearchParams(window.location.search).get("records");
    if (opened === null) return;
    const next = parseRecords(opened);
    if (!next.ok) return;
    setText(formatRecords(next.records));
    setRecords(next.records);
  }, []);

  const parsed = parseRecords(text);
  const error = parsed.ok ? null : RECORDS_ERROR_MESSAGES[parsed.error];
  const fields = useSavingsFields();
  const {
    estimate,
    quote: result,
    loading,
    error: estimateFailed,
    preview,
  } = usePricingEstimate({
    quote: parsed.ok ? { records, term, support } : undefined,
    savings: fields.assumptions,
  });
  const savings = estimate?.savings;
  const savingsResult = savings
    ? {
        ...savings,
        paybackMonths: savings.paybackTenths === null ? null : savings.paybackTenths / 10,
      }
    : null;
  const grid = useMemo(() => publishedGrid(support, metric), [support, metric]);
  const quoteStatus = error
    ? "Enter a record count to see pricing."
    : estimateFailed
      ? "The price estimate couldn’t load. Try changing your inputs."
      : preview
        ? "Updated estimates are available on the live pricing page."
        : "Calculating your estimate…";
  const savingsStatus = fields.assumptions
    ? estimateFailed
      ? "The savings estimate couldn’t load. Try changing your inputs."
      : preview
        ? "Updated estimates are available on the live pricing page."
        : "Calculating your savings…"
    : null;

  const supportLocked = term === "twoYear" || term === "threeYear";
  const errorId = `${id}-records-error`;
  const hintId = `${id}-records-hint`;
  const helperId = `${id}-records-helper`;

  const onText = (value: string) => {
    setText(value);
    const next = parseRecords(value);
    if (next.ok) setRecords(next.records);
  };

  const priced = result?.status === "priced" ? result : null;
  const maxPerYear = priced ? Math.max(...TERMS.map((t) => priced.options[t].perYearCents)) : 0;

  return (
    <div className="pricing-calculator" id="calculator" data-testid="pricing-calculator">
      <div className="pricing-controls">
        <div className="pricing-field">
          <label className="pricing-label" htmlFor={`${id}-records`}>
            Total records across all connected systems
          </label>
          <p id={helperId} className="pricing-note story-muted">
            Count records from every system you connect, added together.
          </p>
          <Input
            id={`${id}-records`}
            inputMode="numeric"
            autoComplete="off"
            value={text}
            aria-invalid={error !== null}
            aria-describedby={error ? `${errorId} ${helperId} ${hintId}` : `${helperId} ${hintId}`}
            onChange={(e) => {
              onText(e.target.value);
            }}
            onBlur={() => {
              if (parsed.ok) setText(formatRecords(parsed.records));
            }}
            className="pricing-records-input tabular-nums"
            data-testid="pricing-records"
          />
          {error && (
            <p id={errorId} className="pricing-error" data-testid="pricing-records-error">
              {error}
            </p>
          )}
          <input
            type="range"
            className="pricing-slider"
            min={0}
            max={CONFIG.SLIDER_STEPS}
            step={1}
            value={recordsToSlider(records)}
            aria-label="Records, on a logarithmic scale"
            aria-valuetext={`${formatRecords(records)} records`}
            onChange={(e) => {
              const next = sliderToRecords(Number(e.target.value));
              setRecords(next);
              setText(formatRecords(next));
            }}
          />
          <p id={hintId} className="pricing-hint story-muted">
            <span>{formatRecords(CONFIG.SLIDER_MIN_RECORDS)}</span>
            <span>Total across every connected system</span>
            <span>{formatRecords(CONFIG.SLIDER_MAX_RECORDS)}</span>
          </p>
        </div>

        <Segmented
          legend="Billing term"
          name={`${id}-term`}
          options={TERMS.map((t) => ({ value: t, label: TERM_LABELS[t] }))}
          value={term}
          onChange={setTerm}
        />

        <div className="pricing-field">
          <label className="pricing-check" data-locked={supportLocked}>
            <input
              type="checkbox"
              checked={supportLocked || support}
              disabled={supportLocked}
              onChange={(e) => {
                setSupport(e.target.checked);
              }}
              data-testid="pricing-support"
            />
            <span>
              {supportLocked ? (
                <>
                  Support <strong>Included</strong>
                </>
              ) : (
                <>Add support (+{pct(CONFIG.SUPPORT_RATE_BP)})</>
              )}
            </span>
          </label>
        </div>
      </div>

      <section className="pricing-result" aria-label="Your price" data-testid="pricing-result">
        <p className="sr-only" aria-live="polite" aria-atomic="true">
          {result ? liveSummary(result) : quoteStatus}
        </p>
        {!result && (
          <p className="story-muted" aria-busy={loading}>
            {preview && !error ? (
              <a href="https://dupezero.com/pricing">{quoteStatus}</a>
            ) : (
              quoteStatus
            )}
          </p>
        )}
        {result?.status === "free" && <FreePanel capRecords={result.capRecords} />}
        {result?.status === "contact-sales" && (
          <ContactPanel
            title="Contact sales"
            body={`Above ${formatRecords(CONFIG.MAX_ESTIMATE_RECORDS)} records, we price with you.`}
          />
        )}
        {result?.status === "contact-us" && (
          <ContactPanel
            title="Contact us for pricing"
            body={`Above ${formatRecords(
              CONFIG.tiers[CONFIG.tiers.length - 1]?.maxRecords ?? 0,
            )} records, pricing is set with you.`}
          />
        )}
        {priced && (
          <>
            <div className="pricing-tier">
              <div>
                <p className="story-eyebrow">Your tier</p>
                <p className="pricing-tier-name" data-testid="pricing-tier">
                  {priced.tier.name}
                </p>
                <p className="story-muted">
                  {priced.tier.capRecords === null
                    ? `${formatRecords(priced.records)} records, custom estimate`
                    : `Up to ${formatRecords(priced.tier.capRecords)} records`}
                </p>
              </div>
              <div className="pricing-list-price">
                {priced.estimate ? (
                  <p>
                    Estimated from{" "}
                    <strong>
                      <RollingFigure value={formatUsd(priced.annualListCents)} />
                    </strong>{" "}
                    per year
                  </p>
                ) : (
                  <p>
                    <strong>
                      <RollingFigure value={formatUsd(priced.annualListCents)} />
                    </strong>{" "}
                    per year, list price
                  </p>
                )}
                {priced.estimate && (
                  <Button asChild variant="outline" size="sm" className="mt-2">
                    <a href={CONFIG.SALES_URL}>Talk to sales</a>
                  </Button>
                )}
              </div>
            </div>

            <div className="pricing-selected" data-testid="pricing-selected">
              <p className="pricing-selected-term">{TERM_LABELS[priced.selected]}</p>
              <OptionFacts option={priced.options[priced.selected]} />
              <p className="story-muted pricing-note">
                {optionNote(priced.options[priced.selected])}
              </p>
            </div>

            <ol className="pricing-options" aria-label="Every billing option, cost per year">
              {TERMS.map((t) => {
                const o = priced.options[t];
                return (
                  <li
                    key={t}
                    data-selected={t === priced.selected}
                    data-cheapest={t === priced.cheapest}
                    data-testid={`pricing-option-${t}`}
                  >
                    <div className="pricing-option-head">
                      <span className="pricing-option-name">
                        {TERM_LABELS[t]}
                        {t === priced.selected && <span className="sr-only"> (selected)</span>}
                      </span>
                      {t === priced.cheapest && (
                        <span className="pricing-badge">Lowest per year</span>
                      )}
                      <span className="pricing-option-figure tabular-nums">
                        <RollingFigure value={formatUsd(o.perYearCents)} />
                        <span className="story-muted"> /yr</span>
                      </span>
                    </div>
                    <div className="pricing-bar-track" aria-hidden="true">
                      <span
                        className="pricing-bar"
                        style={
                          {
                            "--bar-s": String(o.perYearCents / maxPerYear),
                          } as React.CSSProperties
                        }
                      />
                    </div>
                    <p className="pricing-option-meta story-muted tabular-nums">
                      {formatUsd(o.dueAtSignupCents)} first payment · {formatUsd(o.perMonthCents)}
                      /mo · {t === "monthly" ? "baseline" : `saves ${String(o.savingsPct)}%`}
                    </p>
                  </li>
                );
              })}
            </ol>

            {priced.competitor && (
              <p className="pricing-competitor" data-testid="pricing-competitor">
                Comparable competitor list price {formatUsd(priced.competitor.competitorCents)} per
                year:{" "}
                {priced.competitor.differencePct <= 0
                  ? `${String(Math.abs(priced.competitor.differencePct))}% less with DupeZero.`
                  : `${String(priced.competitor.differencePct)}% more with DupeZero.`}
              </p>
            )}
          </>
        )}
      </section>

      <SavingsCalculator
        fields={fields}
        status={savingsStatus}
        result={savingsResult}
        annualCostCents={priced ? priced.options[priced.selected].perYearCents : null}
        costLabel={priced ? `${priced.tier.name}, ${TERM_LABELS[priced.selected]}` : null}
      />

      <section className="pricing-reference" aria-labelledby={`${id}-grid-title`}>
        <div className="pricing-reference-head">
          <h2 id={`${id}-grid-title`}>Every tier, every term</h2>
          <Segmented
            legend="Show"
            name={`${id}-metric`}
            options={GRID_METRICS.map((m) => ({ value: m, label: GRID_METRIC_LABELS[m] }))}
            value={metric}
            onChange={setMetric}
          />
        </div>
        <div
          className="pricing-table-scroll"
          role="region"
          tabIndex={0}
          aria-labelledby={`${id}-grid-title`}
        >
          <table className="pricing-table" data-testid="pricing-grid">
            <caption className="sr-only">
              {GRID_METRIC_LABELS[metric]} by tier and billing term, {support ? "with" : "without"}{" "}
              support on monthly and yearly terms
            </caption>
            <thead>
              <tr>
                <th scope="col">Tier</th>
                {TERMS.map((t) => (
                  <th scope="col" key={t}>
                    {TERM_LABELS[t]}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {grid.map((row) => (
                <tr key={row.label}>
                  <th scope="row">
                    {row.label}
                    <span className="story-muted"> · {formatRecords(row.records)}</span>
                  </th>
                  {TERMS.map((t) => {
                    const cents = row.cells[t];
                    return (
                      <td key={t} className="tabular-nums">
                        {cents === null ? (
                          <a href={CONFIG.SALES_URL} className="story-text-link">
                            Contact us
                          </a>
                        ) : (
                          formatUsd(cents)
                        )}
                      </td>
                    );
                  })}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </section>

      <section className="pricing-cta" aria-label="Get started">
        <div className="pricing-cta-buttons">
          <Button asChild size="lg">
            <Link href={DEMO_PATH}>Book a demo</Link>
          </Button>
          <Button asChild size="lg" variant="outline">
            <a href={CONFIG.SALES_URL}>Talk to sales</a>
          </Button>
        </div>
        <p className="story-muted" data-testid="pricing-bespoke">
          Need an integration built for your own system? Contact us for a project quote.
        </p>
      </section>

      <ul className="pricing-footnotes story-muted">
        <li>
          Price depends only on your total records, counted across every system you connect, added
          together. A record is one person or company record a system sends: counted once however
          often it is re-delivered or updated, and never for activities, tasks or other data we do
          not resolve.
        </li>
        <li>
          For paid plans, records are counted at the start of the term and again at renewal. In
          between, each tier has a {pct(CONFIG.SOFT_BUFFER_BP)} soft buffer above its record cap,
          then we prompt you to upgrade. Any true-up happens at renewal, with no surprise mid-term
          charges.
        </li>
        <li>
          Standard connectors are included at no extra charge, and their setup is part of
          onboarding, which is free on prepaid terms. The number of systems, connectors or orgs
          never changes the price.
        </li>
        <li>Paid tiers include all product features and unlimited users.</li>
        <li>
          See the{" "}
          <DocumentLink className="story-text-link" href="/legal/refunds">
            refund policy
          </DocumentLink>{" "}
          for billing questions.
        </li>
        <li>Prices are in {CONFIG.currency} and subject to change.</li>
      </ul>
    </div>
  );
}
