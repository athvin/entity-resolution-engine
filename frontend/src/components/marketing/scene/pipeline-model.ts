/**
 * The pipeline builder on /product (#1626): one dataset, Accounts, with the
 * sources that feed it, the run that resolves it, and the destinations its
 * golden records go out to.
 *
 * Two rules hold every value here to the product:
 *   - each source and destination is one tests/verified-features.ts marks
 *     VERIFIED (or the owner confirmed), and nothing that is not built yet is
 *     offered — S3 in waits on #1606; S3 out and a trigger you choose per
 *     destination wait on #1607. Each becomes one more entry below once the
 *     inventory says so; no code changes.
 *   - every call the builder prints is an operation in `openapi.public.json`,
 *     with only fields its schema declares. `marketing-pipeline-model.test.ts`
 *     fails otherwise, the way the /docs storyboard's test does.
 *
 * Illustrative values: fictional ids, elided secrets, and record counts that
 * describe one example day, never a capacity or a customer. React-free, so
 * the tests import it directly.
 */

/** The dataset every call addresses — the /docs storyboard's, and home 03's first. */
export const DATASET = {
  slug: "accounts",
  label: "Accounts",
  grain: "One golden record per account",
} as const;

// ---------------------------------------------------------------------------
// Sources

export type Cadence = "hourly" | "daily" | "push" | "upload";

export const CADENCE_LABEL: Record<Cadence, string> = {
  hourly: "Every hour",
  daily: "Every day",
  push: "On push",
  upload: "On upload",
};

export type SourceKey = "salesforce" | "api" | "csv";

export interface SourceSpec {
  readonly key: SourceKey;
  readonly label: string;
  /** What it is, in a few words. */
  readonly how: string;
  /** The cadences a visitor can choose between; the first is the default. */
  readonly cadences: readonly Cadence[];
}

export const SOURCES: readonly SourceSpec[] = [
  {
    key: "salesforce",
    label: "Salesforce",
    how: "Pulled from your org on a schedule",
    cadences: ["hourly", "daily"],
  },
  { key: "api", label: "API push", how: "Your systems send records", cadences: ["push"] },
  { key: "csv", label: "CSV upload", how: "A file you upload", cadences: ["upload"] },
];

// ---------------------------------------------------------------------------
// Destinations

export type DestinationKey = "writeback" | "reads" | "webhook" | "export";

export interface DestinationSpec {
  readonly key: DestinationKey;
  readonly label: string;
  readonly how: string;
  /**
   * When it receives golden records. A fact about the destination today, not
   * a setting: choosing "after every run" or "nightly" per destination is
   * #1607's, and becomes a `triggers` list here when it ships.
   */
  readonly when: string;
  /** What a run does to it, for the day's log; null when a run sends nothing. */
  readonly afterRun: string | null;
}

export const DESTINATIONS: readonly DestinationSpec[] = [
  {
    key: "writeback",
    label: "Salesforce",
    how: "Written back to your org",
    when: "After your approval",
    afterRun: "merges ready to approve",
  },
  {
    key: "reads",
    label: "API",
    how: "Golden records to read",
    when: "Any time",
    afterRun: "golden records updated",
  },
  {
    key: "webhook",
    label: "Signed webhook",
    how: "Your endpoint is called",
    when: "After every run",
    afterRun: "endpoint called",
  },
  {
    key: "export",
    label: "CSV export",
    how: "A snapshot to download",
    when: "On request",
    afterRun: null,
  },
];

// ---------------------------------------------------------------------------
// The run

export type RunCadence = "hourly" | "every6" | "daily";

export const RUN_CADENCES: readonly { key: RunCadence; label: string; cron: string }[] = [
  { key: "every6", label: "Every 6 hours", cron: "0 */6 * * *" },
  { key: "hourly", label: "Every hour", cron: "0 * * * *" },
  { key: "daily", label: "Every day", cron: "0 2 * * *" },
];

// ---------------------------------------------------------------------------
// The pipeline a visitor builds

export interface Pipeline {
  /** The sources in it, with the cadence each was given. */
  readonly sources: Partial<Record<SourceKey, Cadence>>;
  readonly destinations: readonly DestinationKey[];
  readonly run: RunCadence;
}

/** The opening state, and the poster without JavaScript: three in, three out. */
export const POSTER: Pipeline = {
  sources: { salesforce: "hourly", api: "push", csv: "upload" },
  destinations: ["writeback", "reads", "webhook"],
  run: "every6",
};

export function withSource(pipeline: Pipeline, key: SourceKey, cadence?: Cadence): Pipeline {
  const spec = SOURCES.find((source) => source.key === key);
  const chosen = cadence && spec?.cadences.includes(cadence) ? cadence : spec?.cadences[0];
  if (!chosen) return pipeline;
  return { ...pipeline, sources: { ...pipeline.sources, [key]: chosen } };
}

export function withoutSource(pipeline: Pipeline, key: SourceKey): Pipeline {
  const sources = Object.fromEntries(
    Object.entries(pipeline.sources).filter(([source]) => source !== key),
  ) as Pipeline["sources"];
  return { ...pipeline, sources };
}

export function withDestination(pipeline: Pipeline, key: DestinationKey): Pipeline {
  if (pipeline.destinations.includes(key)) return pipeline;
  // Kept in DESTINATIONS order, so a call list and a column never reshuffle.
  const next = DESTINATIONS.map((d) => d.key).filter(
    (k) => k === key || pipeline.destinations.includes(k),
  );
  return { ...pipeline, destinations: next };
}

export function withoutDestination(pipeline: Pipeline, key: DestinationKey): Pipeline {
  return { ...pipeline, destinations: pipeline.destinations.filter((k) => k !== key) };
}

// ---------------------------------------------------------------------------
// One example day, for the timeline

/** One delivery: when in the day it lands (hours, 0–24) and how many records it carries. */
export interface Delivery {
  readonly at: number;
  readonly records: number;
}

/** Illustrative arrivals of API pushes: irregular, as a system's own changes are. */
const PUSHES: readonly Delivery[] = [
  { at: 0.7, records: 3 },
  { at: 2.4, records: 1 },
  { at: 4.1, records: 2 },
  { at: 7.6, records: 5 },
  { at: 9.2, records: 4 },
  { at: 10.8, records: 2 },
  { at: 12.5, records: 6 },
  { at: 14.9, records: 3 },
  { at: 16.3, records: 4 },
  { at: 19.1, records: 2 },
  { at: 21.7, records: 1 },
  { at: 23.2, records: 2 },
];

/** When each source delivers across the example day, at the cadence it was given. */
export function deliveries(key: SourceKey, cadence: Cadence): readonly Delivery[] {
  if (key === "salesforce") {
    // The schedule's own cron: a quarter past every hour, or 01:00 daily.
    return cadence === "daily"
      ? [{ at: 1, records: 286 }]
      : Array.from({ length: 24 }, (_, hour) => ({ at: hour + 0.25, records: 12 }));
  }
  if (key === "api") return PUSHES;
  return [{ at: 10.5, records: 480 }];
}

/** The hours the run fires in the example day, from its cron. */
export function runTimes(run: RunCadence): readonly number[] {
  if (run === "hourly") return Array.from({ length: 24 }, (_, hour) => hour + 1);
  if (run === "daily") return [2];
  return [6, 12, 18, 24];
}

export interface DayState {
  /** Records delivered since the last run, waiting to be resolved. */
  readonly waiting: number;
  /** Records the runs so far have resolved. */
  readonly resolved: number;
  /** How many runs have fired. */
  readonly runs: number;
  /** When the last run fired, or null before the first. */
  readonly lastRun: number | null;
}

/** The dataset at hour `t` of the example day. Pure, so the scene and the tests agree. */
export function dayAt(pipeline: Pipeline, t: number): DayState {
  const arrivals = (Object.entries(pipeline.sources) as [SourceKey, Cadence][])
    .flatMap(([key, cadence]) => deliveries(key, cadence))
    .filter((delivery) => delivery.at <= t)
    .sort((a, b) => a.at - b.at);
  const fired = runTimes(pipeline.run).filter((at) => at <= t);
  const lastRun = fired.at(-1) ?? null;
  const resolved = arrivals
    .filter((delivery) => lastRun !== null && delivery.at <= lastRun)
    .reduce((sum, delivery) => sum + delivery.records, 0);
  const waiting = arrivals
    .filter((delivery) => lastRun === null || delivery.at > lastRun)
    .reduce((sum, delivery) => sum + delivery.records, 0);
  return { waiting, resolved, runs: fired.length, lastRun };
}

/** `14:30`-style, for the timeline's clock. */
export function clock(hours: number): string {
  const whole = Math.floor(hours);
  const minutes = Math.round((hours - whole) * 60);
  const h = minutes === 60 ? whole + 1 : whole;
  const m = minutes === 60 ? 0 : minutes;
  return `${String(h).padStart(2, "0")}:${String(m).padStart(2, "0")}`;
}

// ---------------------------------------------------------------------------
// The calls a customer would send for it

export type JsonValue =
  string | number | boolean | readonly JsonValue[] | { readonly [field: string]: JsonValue };

export interface Call {
  /** Stable, for React keys and tests. */
  readonly id: string;
  /** Which piece of the pipeline it sets up. */
  readonly piece: "connection" | SourceKey | "run" | DestinationKey;
  /** A few words on what it does. */
  readonly what: string;
  readonly method: "GET" | "POST";
  /** The operation exactly as `openapi.public.json` keys it. */
  readonly operation: string;
  readonly query?: string;
  readonly body?: { readonly [field: string]: JsonValue };
  /** A form field or header instead of a JSON body. */
  readonly line?: string;
}

/** Illustrative ids: shortened UUIDv7 text, as the /docs storyboard shows them. */
const CONNECTION_ID = "01a219c0…9f2d";

const SALESFORCE_CRON: Partial<Record<Cadence, string>> = {
  hourly: "15 * * * *",
  daily: "0 1 * * *",
};

const DS = "/v1/orgs/{org}/datasets/{ds}";

/**
 * Every call the pipeline takes, in the order a customer would make them: the
 * org's Salesforce connection once, each source, the run, each destination.
 */
export function calls(pipeline: Pipeline): readonly Call[] {
  const out: Call[] = [];
  const usesSalesforce =
    pipeline.sources.salesforce !== undefined || pipeline.destinations.includes("writeback");
  if (usesSalesforce) {
    out.push({
      id: "connection",
      piece: "connection",
      what: "Connect your Salesforce org, once for every dataset",
      method: "POST",
      operation: "/v1/orgs/{org}/connections",
      body: {
        name: "Acme production",
        instance_url: "https://acme.my.salesforce.com",
        client_id: "3MVG9…",
        client_secret: "…",
      },
    });
  }
  for (const source of SOURCES) {
    const cadence = pipeline.sources[source.key];
    if (cadence === undefined) continue;
    if (source.key === "salesforce") {
      out.push({
        id: "source-salesforce",
        piece: "salesforce",
        what: `Pull Accounts ${cadence === "daily" ? "every day" : "every hour"}`,
        method: "POST",
        operation: `${DS}/schedules`,
        body: {
          kind: "extract",
          cron: SALESFORCE_CRON[cadence] ?? "15 * * * *",
          params: { connection_id: CONNECTION_ID, object: "Account", source: "salesforce" },
        },
      });
    } else if (source.key === "api") {
      out.push({
        id: "source-api",
        piece: "api",
        what: "Push records whenever they change",
        method: "POST",
        operation: `${DS}/records/ingest`,
        body: {
          source: "api",
          records: [{ id: "A-1042", name: "Meridian Supply", website: "meridiansupply.example" }],
        },
      });
    } else {
      out.push({
        id: "source-csv",
        piece: "csv",
        what: "Upload a file",
        method: "POST",
        operation: `${DS}/imports`,
        query: "?source=csv",
        line: "file=@accounts.csv",
      });
    }
  }
  const run = RUN_CADENCES.find((entry) => entry.key === pipeline.run) ?? RUN_CADENCES[0];
  if (run) {
    out.push({
      id: "run",
      piece: "run",
      what: `Resolve what arrived, ${run.label.toLowerCase()}`,
      method: "POST",
      operation: `${DS}/schedules`,
      body: { kind: "run_all_incremental", cron: run.cron },
    });
  }
  for (const key of pipeline.destinations) {
    if (key === "writeback") {
      out.push(
        {
          id: "dest-writeback-generate",
          piece: "writeback",
          what: "Preview the merges for Salesforce",
          method: "POST",
          operation: `${DS}/merge-previews/generate`,
        },
        {
          id: "dest-writeback-apply",
          piece: "writeback",
          what: "Write the approved ones back",
          method: "POST",
          operation: `${DS}/merge-previews/apply`,
        },
      );
    } else if (key === "reads") {
      out.push({
        id: "dest-reads",
        piece: "reads",
        what: "Read golden records",
        method: "GET",
        operation: `${DS}/golden-records`,
        query: "?limit=100",
      });
    } else if (key === "webhook") {
      out.push({
        id: "dest-webhook",
        piece: "webhook",
        what: "Call your endpoint after every run",
        method: "POST",
        operation: "/v1/orgs/{org}/webhooks",
        body: {
          url: "https://hooks.example.com/accounts",
          events: ["job.succeeded"],
          dataset: DATASET.slug,
        },
      });
    } else {
      out.push({
        id: "dest-export",
        piece: "export",
        what: "Export a snapshot as CSV",
        method: "POST",
        operation: `${DS}/exports`,
        body: { kind: "golden", format: "csv" },
      });
    }
  }
  return out;
}

/** The path as printed: `{ds}` filled with the dataset, `{org}` left for the reader's own. */
export function printedPath(call: Call): string {
  return (
    call.operation.replace("{ds}", DATASET.slug).replace("{org}", "$ER_ORG") + (call.query ?? "")
  );
}
