/** Fictional presentation data, never customer configuration or a capacity claim. */
export const SOURCE_NAMES = [
  "Google Sheets",
  "Salesforce",
  "SFTP",
  "S3 files",
  "Shopify",
  "Custom API",
  "HubSpot",
  "ZoomInfo",
] as const;

/**
 * The sources above with no ready connector: each would be a custom
 * integration scoped with the customer, which the owner has confirmed DupeZero
 * builds (docs/feature-inventory.md). Labelled where they are shown, so the
 * picker never reads as a connector list. Salesforce, S3 files and a
 * customer's own API are what DupeZero connects to today.
 */
export const CUSTOM_SOURCES: ReadonlySet<string> = new Set([
  "Google Sheets",
  "SFTP",
  "Shopify",
  "HubSpot",
  "ZoomInfo",
]);
/**
 * What one golden record stands for. A dataset resolves exactly one kind of
 * record, fixed when it is created, and the product has two: person and
 * account (docs/feature-inventory.md, "People and companies"). So every demo
 * dataset is one of these, however it is named.
 */
export type DatasetGrain = "person" | "company";
export const GRAIN_LABEL: Record<DatasetGrain, string> = {
  person: "People",
  company: "Companies",
};

/**
 * Three datasets a buyer would set up. Accounts comes first because the page
 * opens on it: its golden record is Meridian Supply (scene/meridian.ts), the
 * company the hero and the dedupe close-up follow. Each `example` is the
 * fictional record its golden card and inspect dialog show.
 */
export const DEMO_DATASETS = [
  {
    name: "Accounts",
    grain: "company",
    grainLine: "One golden record per account",
    // Salesforce, S3 files, Custom API, HubSpot.
    sources: [1, 3, 5, 6],
    example: {
      golden: "Meridian Supply",
      entity: "E-1042",
      before: "Meridian Supply / MERIDIAN SUPPLY",
      identifier: "ACCT-042",
    },
  },
  {
    name: "Customers",
    grain: "person",
    grainLine: "One golden record per customer",
    // Google Sheets, Salesforce, Shopify, HubSpot.
    sources: [0, 1, 4, 6],
    example: {
      golden: "Nora Ellison",
      entity: "E-3108",
      before: "Nora Ellison / N. ELLISON",
      identifier: "nora.ellison@mail.example",
    },
  },
  {
    name: "Suppliers",
    grain: "company",
    grainLine: "One golden record per supplier",
    // Google Sheets, SFTP, S3 files, Custom API.
    sources: [0, 2, 3, 5],
    // The manufacturing page's supplier (pages/solutions-content.ts), the same entity.
    example: {
      golden: "Kestrel Fasteners",
      entity: "E-2742",
      before: "Kestrel Fasteners / KESTREL FASTENERS LTD",
      identifier: "VND-318",
    },
  },
] as const satisfies readonly {
  name: string;
  grain: DatasetGrain;
  grainLine: string;
  sources: readonly number[];
  example: { golden: string; entity: string; before: string; identifier: string };
}[];
// Continuous quadratic travel gives small workloads more room on the track.
export const VOLUME_MIN = 1_000;
export const VOLUME_MAX = 10_000_000;
export const DEFAULT_VOLUME_POSITION =
  Math.sqrt((100_000 - VOLUME_MIN) / (VOLUME_MAX - VOLUME_MIN)) * 100;
export function volumeAtPosition(position: number) {
  const progress = Math.max(0, Math.min(100, position)) / 100;
  return Math.round(VOLUME_MIN + (VOLUME_MAX - VOLUME_MIN) * progress ** 2);
}
export function packetCount(position: number) {
  return 2 + Math.round(Math.max(0, Math.min(100, position)) / 25);
}
export function volumeLabel(value: number) {
  return new Intl.NumberFormat("en-US").format(value);
}
