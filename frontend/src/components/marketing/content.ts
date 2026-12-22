/** Shared copy for the public, industry-independent marketing surface. */
export const HERO = {
  title: "Entity Resolution & CRM Deduplication Software | DupeZero",
  headline: "Entity resolution\nyou can defend.",
  subhead:
    "Find, review and resolve duplicate customer records across Salesforce and your other systems, with the evidence behind every match. See how DupeZero works.",
  primaryCta: "Open the app",
  secondaryCta: "See how it works",
} as const;

/**
 * What DupeZero is, in one sentence the page shows and its Organization
 * structured data repeats (structured-data.tsx).
 */
export const COMPANY_DESCRIPTION =
  "DupeZero is entity resolution and data quality software that finds, reviews and resolves duplicate records across enterprise data systems, including Salesforce.";

export const FAQ = {
  heading: "Your data does not have to fit an industry template.",
  items: [
    {
      q: "Is DupeZero built for a particular industry?",
      a: "No. DupeZero resolves two kinds of record, people and companies, from any industry, and you configure the matching and survivorship rules around your own data.",
    },
    {
      q: "What if our source is not a standard integration?",
      a: "We build the connection with you. That includes custom APIs, internal databases, file feeds, and business applications. The integration is scoped around your system’s access methods and data model.",
    },
    {
      q: "Where can the resolved data go?",
      a: "Out as CSV exports and signed webhook events, which any system can take in, and back into Salesforce, with a preview, an approval and a journal you can undo. A documented API for results is open at api.dupezero.com.",
    },
    {
      q: "Does a person need to approve every match?",
      a: "No. You configure thresholds and review policy. Matches can be resolved automatically, while cases that need attention can be inspected with their evidence.",
    },
    {
      q: "What if a match is wrong?",
      a: "Record that two records are, or are not, the same entity. These assertions guide reconciliation and remain separate from the trained model, so a correction is not simply forgotten during retraining.",
    },
    {
      q: "Is the example on this page using live data?",
      a: "No. These are interactive illustrations using fictional records. Try different datasets, inspect a flowing record, or follow a decision through an audit; connecting your own data happens in a configured DupeZero environment.",
    },
  ],
} as const;

export const CLOSING_CTA = {
  heading: "Your sources. Your rules. Your destinations.",
  body: "Start with the records you need to trust. Bring the systems you already use.",
  cta: "Open the app",
} as const;

export const FOOTER = {
  tagline: "Entity resolution you can defend.",
  note: "DupeZero",
} as const;

/** The /pricing page. Figures come from src/lib/pricing/config.ts, never from here. */
export const PRICING = {
  eyebrow: "Pricing",
  heading: "Pricing that follows your records.",
  intro:
    "Use your total record count across connected systems to estimate the cost of a paid plan. Online payments are not yet available.",
  metaDescription:
    "Estimate DupeZero pricing: priced only on the total records you connect across every system. Compare monthly, yearly and multi-year billing.",
  /** The free account (#1632). Its record figure is PRICING_CONFIG.FREE_PLAN_RECORDS. */
  free: {
    eyebrow: "Free account",
    heading: (records: string) =>
      `Create an account free — your first ${records} records are on us.`,
    body: (records: string) =>
      `Continue with Google to create your workspace. It holds up to ${records} records at no cost, and needs no card. Past ${records}, the tiers below apply.`,
    cta: "Start free",
  },
};
