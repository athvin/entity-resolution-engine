import { sliderToRecords } from "@/lib/pricing/calculator";
import { PRICING_CONFIG } from "@/lib/pricing/config";

import {
  KESTREL_EXAMPLE,
  MERIDIAN_EXAMPLE,
  NORA_EXAMPLE,
  type SceneExample,
} from "../scene/examples";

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
 * builds (tests/verified-features.ts). Labelled where they are shown, so the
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
 * account (tests/verified-features.ts, "People and companies"). So every demo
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
 * company the hero follows. Each `scene` is the fictional record the dedupe
 * close-up follows for that dataset (scene/examples.ts); `example` is what its
 * golden card and inspect dialog show, named from the same record.
 */
export const DEMO_DATASETS = [
  {
    name: "Accounts",
    grain: "company",
    grainLine: "One golden record per account",
    // Salesforce, S3 files, Custom API, HubSpot.
    sources: [1, 3, 5, 6],
    scene: MERIDIAN_EXAMPLE,
    example: {
      golden: MERIDIAN_EXAMPLE.name,
      entity: MERIDIAN_EXAMPLE.entity,
      before: "Meridian Supply / MERIDIAN SUPPLY",
      identifier: "meridiansupply.example",
    },
  },
  {
    name: "Customers",
    grain: "person",
    grainLine: "One golden record per customer",
    // Google Sheets, Salesforce, Shopify, HubSpot.
    sources: [0, 1, 4, 6],
    scene: NORA_EXAMPLE,
    example: {
      golden: NORA_EXAMPLE.name,
      entity: NORA_EXAMPLE.entity,
      before: "Nora Ellison / NORA ELLISON",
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
    scene: KESTREL_EXAMPLE,
    example: {
      golden: KESTREL_EXAMPLE.name,
      entity: KESTREL_EXAMPLE.entity,
      before: "Kestrel Fasteners / KESTREL FASTENERS LTD",
      identifier: "kestrel.example",
    },
  },
] as const satisfies readonly {
  name: string;
  grain: DatasetGrain;
  grainLine: string;
  sources: readonly number[];
  scene: SceneExample;
  example: { golden: string; entity: string; before: string; identifier: string };
}[];
/**
 * The volume is the pricing unit — records across your sources — on /pricing's
 * own slider: the same range and log scale, through the calculator's
 * `sliderToRecords`, so any count set here is one /pricing can open on. The
 * position runs 0–100 (a percentage of that slider's steps); the log scale
 * gives small workloads most of the track.
 */
const LOG_MIN = Math.log10(PRICING_CONFIG.SLIDER_MIN_RECORDS);
const LOG_MAX = Math.log10(PRICING_CONFIG.SLIDER_MAX_RECORDS);
export function volumeAtPosition(position: number) {
  const clamped = Math.max(0, Math.min(100, position));
  return sliderToRecords((clamped / 100) * PRICING_CONFIG.SLIDER_STEPS);
}
/** Where 100,000 records sits, exactly: the page opens on the Standard tier. */
export const DEFAULT_VOLUME_POSITION = ((5 - LOG_MIN) / (LOG_MAX - LOG_MIN)) * 100;
/** Illustrative density: two to four records in flight per wire, never a throughput. */
export function packetCount(position: number) {
  return 2 + Math.floor(Math.max(0, Math.min(100, position)) / 34);
}
export function volumeLabel(value: number) {
  return new Intl.NumberFormat("en-US").format(value);
}
