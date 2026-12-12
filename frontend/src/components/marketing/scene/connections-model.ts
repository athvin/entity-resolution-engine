/**
 * The connections board on /integrations (#1631): a shelf of connections, two
 * datasets, and the bindings a visitor makes between them.
 *
 * Today's truthful framing, which the copy and these values both keep:
 *   - a Salesforce connection belongs to the organisation. It is registered
 *     once (`POST /v1/orgs/{org}/connections`) and any dataset can pull from
 *     it on a schedule or write back to it, so one card can bind to both
 *     datasets, on either side;
 *   - CSV files, API calls and webhooks are set per dataset: each binding is
 *     that dataset's own upload, endpoint or subscription.
 * The general model — any connection, set up once, bound to any dataset in
 * either direction — is #1604 and #1605; when they ship, `scope` becomes
 * "org" for every connection here and the copy says so.
 *
 * Only connections tests/verified-features.ts marks VERIFIED (or the owner
 * confirmed) are on the shelf. S3 waits on #1606 (in) and #1607 (out), SFTP
 * on its tickets' reopening under #1602; each is one more entry in
 * CONNECTIONS when it ships. React-free, so the tests import it directly.
 */

export type Side = "in" | "out";

export type ConnectionKey = "salesforce" | "api" | "csv" | "webhook";

export interface ConnectionSpec {
  readonly key: ConnectionKey;
  readonly label: string;
  /** What it is, in a few words. */
  readonly how: string;
  /** Whether one connection serves every dataset, or each dataset has its own. */
  readonly scope: "org" | "dataset";
  /** The chip a binding shows on each side it supports: its cadence in, its trigger out. */
  readonly sides: Partial<Record<Side, string>>;
  /** Where its documentation is. */
  readonly docs: string;
}

export const CONNECTIONS: readonly ConnectionSpec[] = [
  {
    key: "salesforce",
    label: "Salesforce",
    how: "Your org, through the DupeZero app",
    scope: "org",
    sides: { in: "Pulled every hour", out: "Written back after approval" },
    docs: "/docs/api#api-organization",
  },
  {
    key: "api",
    label: "API",
    how: "Your systems push records and read golden ones",
    scope: "dataset",
    sides: { in: "On push", out: "Read any time" },
    docs: "/docs/api#api-ingest",
  },
  {
    key: "csv",
    label: "CSV file",
    how: "Upload a file, or export a snapshot",
    scope: "dataset",
    sides: { in: "On upload", out: "Exported on request" },
    docs: "/docs#ingestion",
  },
  {
    key: "webhook",
    label: "Signed webhook",
    how: "Your endpoint is called when things change",
    scope: "dataset",
    sides: { out: "After every run" },
    docs: "/docs/api#api-webhooks",
  },
];

export interface DatasetSpec {
  readonly key: "customers" | "accounts";
  readonly label: string;
  readonly grain: string;
}

/** Home 03's first two datasets, one of each grain the product resolves. */
export const DATASETS: readonly DatasetSpec[] = [
  { key: "customers", label: "Customers", grain: "One golden record per customer" },
  { key: "accounts", label: "Accounts", grain: "One golden record per account" },
];

export type DatasetKey = DatasetSpec["key"];

export interface Binding {
  readonly connection: ConnectionKey;
  readonly dataset: DatasetKey;
  readonly side: Side;
}

export function bindingId(binding: Binding): string {
  return `${binding.connection}-${binding.dataset}-${binding.side}`;
}

/** Whether a connection can be bound on a side at all. */
export function supports(connection: ConnectionKey, side: Side): boolean {
  return CONNECTIONS.find((spec) => spec.key === connection)?.sides[side] !== undefined;
}

/**
 * The opening state, and the poster without JavaScript: one Salesforce
 * connection feeding both datasets and taking Accounts' golden records back,
 * with a per-dataset file, push and webhook beside it.
 */
export const POSTER: readonly Binding[] = [
  { connection: "salesforce", dataset: "customers", side: "in" },
  { connection: "salesforce", dataset: "accounts", side: "in" },
  { connection: "salesforce", dataset: "accounts", side: "out" },
  { connection: "api", dataset: "customers", side: "in" },
  { connection: "csv", dataset: "accounts", side: "in" },
  { connection: "webhook", dataset: "customers", side: "out" },
];

/** Every binding the board can hold, in a fixed order: connection, dataset, side. */
export const ALL_BINDINGS: readonly Binding[] = CONNECTIONS.flatMap((connection) =>
  DATASETS.flatMap((dataset) =>
    (["in", "out"] as const)
      .filter((side) => connection.sides[side] !== undefined)
      .map((side) => ({ connection: connection.key, dataset: dataset.key, side })),
  ),
);

export function has(bindings: readonly Binding[], binding: Binding): boolean {
  return bindings.some((b) => bindingId(b) === bindingId(binding));
}

/** Add or remove one binding, keeping ALL_BINDINGS order. An unsupported side is refused. */
export function toggle(bindings: readonly Binding[], binding: Binding): readonly Binding[] {
  if (!supports(binding.connection, binding.side)) return bindings;
  const on = !has(bindings, binding);
  return ALL_BINDINGS.filter((b) => (bindingId(b) === bindingId(binding) ? on : has(bindings, b)));
}

/** How many datasets a connection is bound to, on either side. */
export function datasetsUsing(bindings: readonly Binding[], connection: ConnectionKey): number {
  return new Set(bindings.filter((b) => b.connection === connection).map((b) => b.dataset)).size;
}

/**
 * How many connections the bindings take to set up: an org-scoped connection
 * once however many datasets use it, a dataset-scoped one once per dataset.
 */
export function setups(bindings: readonly Binding[]): number {
  let count = 0;
  for (const spec of CONNECTIONS) {
    const used = datasetsUsing(bindings, spec.key);
    if (used === 0) continue;
    count += spec.scope === "org" ? 1 : used;
  }
  return count;
}
