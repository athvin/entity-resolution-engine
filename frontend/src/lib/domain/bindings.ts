import type { components } from "@/lib/api/schema";
import { describeCron } from "@/lib/domain/cron";
import { carries, type Connection } from "@/lib/domain/connections";

/**
 * A dataset's pipeline (#1608): the bindings that attach connections to it
 * (#1605) — sources in, each on its own cadence, and destinations out — read
 * into the words the Pipeline screen prints.
 *
 * Pure and React-free, so the tests import it directly.
 */

/** One binding as er-server lists it. */
export type Binding = components["schemas"]["BindingItem"];

/** A destination's most recent delivery, summarised over its result kinds (#1607). */
export type LastDelivery = components["schemas"]["LastDelivery"];

/** One row of a destination's delivery journal: one result kind of one run. */
export type DeliveryRow = components["schemas"]["DeliveryItem"];

/** What `POST …/deliveries` answers: the `deliver` job it queued. */
export type DeliveryQueued = components["schemas"]["DeliveryQueued"];

/**
 * What this build can honestly offer, and the seam for what it cannot yet.
 *
 * A binding is only half the feature: something has to act on it. When a
 * binding's machinery is not merged, the binding is not offered — a source
 * that is never polled or a destination that never receives anything would
 * be a promise the product does not keep:
 *
 * - `s3Ingress` — the poller reading S3 source bindings (#1606). On since
 *   that merged (ce7e5400): the poller lists each S3 source binding's
 *   `[<dir>/]{source}/*.csv` on its cadence. Off, an S3 connection is listed
 *   in the source picker but not choosable, with the reason.
 * - `delivery` — pushing results to a destination after each run or on a
 *   schedule (#1607). On since that merged (1906f24b): a destination gets a
 *   `deliver` job after each run or on its cron, and reports how its last
 *   delivery went. Off, adding a file destination is not offered.
 *
 * Bindings made through the API before their machinery lands are still
 * shown, with a state that says nothing acts on them yet. Turning a flag on
 * is the whole change when its ticket merges. The marketing pipeline holds
 * back the same things (`components/marketing/scene/pipeline-model.ts`).
 */
export interface PipelineLive {
  readonly s3Ingress: boolean;
  readonly delivery: boolean;
}

export const PIPELINE_LIVE: PipelineLive = { s3Ingress: true, delivery: true };

/** The cadence meaning "poll on every dispatcher tick" — er-server's `CONTINUOUS`. */
export const CONTINUOUS = "continuous";

/** The trigger meaning "after each successful run" — er-server's `AFTER_RUN`. */
export const AFTER_RUN = "after_run";

/** The result kinds a destination can deliver, in er-server's order (`RESULT_KINDS`). */
export const RESULT_KINDS: readonly { key: string; label: string }[] = [
  { key: "golden", label: "Golden records" },
  { key: "duplicates", label: "Duplicate groups" },
  { key: "lineage", label: "Lineage" },
  { key: "entity_events", label: "Entity changes" },
];

/** The file formats a destination writes (`FORMATS`). */
export const FORMATS: readonly string[] = ["csv", "jsonl", "parquet"];

/** The key a destination gets when it names none (`DEFAULT_PATH_TEMPLATE`). */
export const DEFAULT_PATH_TEMPLATE = "{dataset}/{run_id}/{kind}.{format}";

/** The S3 key pattern a source gets when it names none (`DEFAULT_KEY_PATTERN`). */
export const DEFAULT_KEY_PATTERN = "{source}/*.csv";

/**
 * The key pattern for an S3 source read from `folder` under the connection's
 * prefix: `<folder>/{source}/*.csv`, or nothing for the default. The poller
 * reads exactly the shape `[<dir>/]{source}/*.csv` (#1606) and er-server
 * refuses any other, so the form asks for the folder and builds the rest.
 * `null` when the folder is not one: a `{`, a `*` or a `..` segment.
 */
export function keyPatternFor(folder: string): string | null | undefined {
  const dir = folder.trim().replace(/^\/+|\/+$/g, "");
  if (dir === "") return undefined;
  if (/[{}*]/.test(dir) || dir.split("/").some((seg) => seg === "" || seg === "..")) {
    return null;
  }
  return `${dir}/${DEFAULT_KEY_PATTERN}`;
}

export function isSource(binding: Pick<Binding, "direction">): boolean {
  return binding.direction === "ingress";
}

export function isDestination(binding: Pick<Binding, "direction">): boolean {
  return binding.direction === "egress";
}

/** `describeCron`'s phrase as a line of its own: "every day …" → "Every day …". */
function cronLine(cron: string): string {
  const words = describeCron(cron);
  return words ? `${words.charAt(0).toUpperCase()}${words.slice(1)}` : cron;
}

/** A cron or `continuous`, in words; the raw cron when it has none. */
export function describeCadence(cadence: string | null | undefined): string {
  if (!cadence) return "No cadence";
  if (cadence === CONTINUOUS) return "As files arrive, checked every minute";
  return cronLine(cadence);
}

/** `after_run` or a cron, in words; the raw cron when it has none. */
export function describeTrigger(trigger: string | null | undefined): string {
  if (!trigger) return "No trigger";
  if (trigger === AFTER_RUN) return "After every run";
  return cronLine(trigger);
}

export function resultKindLabel(kind: string): string {
  return RESULT_KINDS.find((k) => k.key === kind)?.label ?? kind;
}

/** A destination's result kinds as one phrase: "Golden records, lineage". */
export function describeKinds(kinds: readonly string[] | null | undefined): string {
  const labels = (kinds ?? []).map(resultKindLabel);
  if (labels.length === 0) return "Nothing";
  const [first, ...rest] = labels;
  return [first, ...rest.map((label) => label.toLowerCase())].join(", ");
}

function field(read: unknown, key: string): unknown {
  return typeof read === "object" && read !== null ? (read as Record<string, unknown>)[key] : null;
}

/**
 * What a source reads, in a line: "Account, records changed since the last
 * pull" for Salesforce; the key pattern for S3. `null` when the read spec
 * says nothing this screen can put in words.
 */
export function describeRead(
  binding: Pick<Binding, "provider" | "read" | "source">,
): string | null {
  if (binding.provider === "salesforce") {
    const object = field(binding.read, "object");
    if (typeof object !== "string" || !object.trim()) return null;
    const mode =
      field(binding.read, "mode") === "full"
        ? "every record each time"
        : "records changed since the last pull";
    const where = field(binding.read, "where");
    const filtered = typeof where === "string" && where.trim() ? `, where ${where.trim()}` : "";
    return `${object.trim()}, ${mode}${filtered}`;
  }
  if (binding.provider === "s3") {
    const pattern = field(binding.read, "key_pattern");
    const raw =
      typeof pattern === "string" && pattern.trim() ? pattern.trim() : DEFAULT_KEY_PATTERN;
    return binding.source ? raw.replaceAll("{source}", binding.source) : raw;
  }
  return null;
}

export type BindingTone = "positive" | "caution" | "neutral";

/**
 * Whether anything acts on this binding yet, when the answer is "not yet".
 * `null` means it is live and needs no word. Never says "working": a live
 * binding's health is its connection's test and its last landed delivery,
 * which the row shows on their own.
 */
export function bindingCaveat(
  binding: Pick<Binding, "direction" | "provider">,
  live: PipelineLive,
): { tone: BindingTone; label: string; detail: string } | null {
  if (isSource(binding) && binding.provider === "s3" && !live.s3Ingress) {
    return {
      tone: "caution",
      label: "Not polled yet",
      detail: "Pulling from S3 is not switched on yet, so nothing reads this source's files.",
    };
  }
  if (isDestination(binding) && !live.delivery) {
    return {
      tone: "caution",
      label: "Not delivering yet",
      detail: "Result delivery is not switched on yet, so nothing is written here after a run.",
    };
  }
  return null;
}

/** One lane of the pipeline's left side: a published config source, and its pull. */
export interface SourceLane {
  source: string;
  priority_rank: number | null;
  binding: Binding | null;
}

/**
 * The sources side, one lane per published config source in config order,
 * each with the binding that pulls into it (er-server allows one per source).
 * A binding whose source the published config no longer declares is still a
 * lane — it exists, and hiding it would hide something an admin must remove.
 */
export function sourceLanes(
  sources: readonly { name: string; priority_rank: number | null }[],
  bindings: readonly Binding[],
): SourceLane[] {
  const pulls = bindings.filter(isSource);
  const lanes: SourceLane[] = sources.map((s) => ({
    source: s.name,
    priority_rank: s.priority_rank,
    binding: pulls.find((b) => b.source === s.name) ?? null,
  }));
  for (const orphan of pulls) {
    if (orphan.source && !lanes.some((lane) => lane.source === orphan.source)) {
      lanes.push({ source: orphan.source, priority_rank: null, binding: orphan });
    }
  }
  return lanes;
}

/** The published sources nothing pulls into yet: what a new pull can feed. */
export function unboundSources(lanes: readonly SourceLane[]): string[] {
  return lanes.filter((lane) => lane.binding === null).map((lane) => lane.source);
}

/** A connection in a picker: whether it can be chosen, and if not, why not. */
export interface Offer {
  connection: Connection;
  offered: boolean;
  reason: string | null;
}

/**
 * The connections a new source can pull from: those that carry data in.
 * Salesforce is offered; S3 only once its poller reads bindings.
 */
export function sourceOffers(connections: readonly Connection[], live: PipelineLive): Offer[] {
  return connections
    .filter((c) => c.active && carries(c, "ingress"))
    .map((connection) => {
      if (connection.provider === "s3" && !live.s3Ingress) {
        return { connection, offered: false, reason: "pulling from S3 is not switched on yet" };
      }
      if (connection.provider !== "s3" && connection.provider !== "salesforce") {
        return { connection, offered: false, reason: "this screen cannot set it up" };
      }
      return { connection, offered: true, reason: null };
    });
}

/**
 * The connections a new destination can deliver to: S3 connections that carry
 * data out, once delivery exists. Salesforce writeback is its own surface
 * (writeback policies), and er-server refuses a Salesforce file destination.
 */
export function destinationOffers(connections: readonly Connection[], live: PipelineLive): Offer[] {
  return connections
    .filter((c) => c.active && carries(c, "egress") && c.provider === "s3")
    .map((connection) =>
      live.delivery
        ? { connection, offered: true, reason: null }
        : { connection, offered: false, reason: "result delivery is not switched on yet" },
    );
}

/** The fields a new source's form collects, as raw input. */
export interface SourceFields {
  connection: Pick<Connection, "id" | "provider"> | null;
  source: string;
  cadence: string;
  // Salesforce
  object: string;
  mode: "incremental" | "full";
  where: string;
  // S3: the folder under the connection's prefix that holds the source's own folder.
  folder: string;
}

export interface SourceBody {
  connection_id: string;
  direction: "ingress";
  source: string;
  cadence: string;
  read: Record<string, string>;
}

export type BodyResult<T> = { ok: true; body: T } | { ok: false; error: string };

/**
 * A new source binding's body, or the first thing missing from it. As with a
 * connection, the shapes (a runnable cron, a valid object, a key pattern) are
 * er-server's to judge, and its 422 says which.
 */
export function sourceBody(fields: SourceFields): BodyResult<SourceBody> {
  if (!fields.connection) return { ok: false, error: "Choose a connection to pull from." };
  const source = fields.source.trim();
  if (!source) return { ok: false, error: "Choose the source this pull feeds." };
  const cadence = fields.cadence.trim();
  if (!cadence) return { ok: false, error: "Choose how often to pull." };
  const base = {
    connection_id: fields.connection.id,
    direction: "ingress" as const,
    source,
    cadence,
  };
  if (fields.connection.provider === "salesforce") {
    const object = fields.object.trim();
    if (!object) return { ok: false, error: "Name the Salesforce object to pull, like Account." };
    const where = fields.where.trim();
    return {
      ok: true,
      body: { ...base, read: { object, mode: fields.mode, ...(where ? { where } : {}) } },
    };
  }
  const pattern = keyPatternFor(fields.folder);
  if (pattern === null) {
    return { ok: false, error: "The folder is a path like inbound or exports/daily." };
  }
  return { ok: true, body: { ...base, read: pattern ? { key_pattern: pattern } : {} } };
}

/** The fields a new destination's form collects. */
export interface DestinationFields {
  connection: Pick<Connection, "id"> | null;
  result_kinds: readonly string[];
  format: string;
  trigger: string;
  path_template: string;
}

export interface DestinationBody {
  connection_id: string;
  direction: "egress";
  result_kinds: string[];
  format: string;
  trigger: string;
  path_template?: string;
}

export function destinationBody(fields: DestinationFields): BodyResult<DestinationBody> {
  if (!fields.connection) return { ok: false, error: "Choose a connection to deliver to." };
  const kinds = RESULT_KINDS.map((k) => k.key).filter((k) => fields.result_kinds.includes(k));
  if (kinds.length === 0) return { ok: false, error: "Choose at least one result to deliver." };
  if (!FORMATS.includes(fields.format)) return { ok: false, error: "Choose a file format." };
  // er-server refuses this pairing at save time (`kinds_in_format`); saying
  // so here saves the round trip.
  if (fields.format === "csv" && kinds.includes("duplicates")) {
    return {
      ok: false,
      error:
        "Duplicate groups are delivered as JSONL or Parquet — a group's member list does not flatten into CSV.",
    };
  }
  const trigger = fields.trigger.trim();
  if (!trigger) return { ok: false, error: "Choose when to deliver." };
  const template = fields.path_template.trim();
  return {
    ok: true,
    body: {
      connection_id: fields.connection.id,
      direction: "egress",
      result_kinds: kinds,
      format: fields.format,
      trigger,
      ...(template ? { path_template: template } : {}),
    },
  };
}

/** The counts a delivery receipt carries — what the "last landed" line reads. */
export interface LandedCounts {
  new_count: number;
  changed_count: number;
  unchanged_count: number;
  tombstone_count: number;
}

/**
 * What a delivery did, in a line: "12 new, 3 changed, 1 removed". Zeros are
 * left out; a delivery that changed nothing says so, because an identical
 * delivery is a fact worth reading, not a failure.
 */
export function describeLanded(counts: LandedCounts): string {
  const parts = [
    [counts.new_count, "new"],
    [counts.changed_count, "changed"],
    [counts.tombstone_count, "removed"],
  ] as const;
  const said = parts
    .filter(([n]) => n > 0)
    .map(([n, word]) => `${n.toLocaleString("en-US")} ${word}`);
  if (said.length > 0) return said.join(", ");
  return counts.unchanged_count > 0
    ? `${counts.unchanged_count.toLocaleString("en-US")} unchanged — nothing new`
    : "empty — nothing in it";
}

/**
 * A receipt's time as an instant. `/imports/recent` serves naive lake text
 * (`YYYY-MM-DD HH:MM:SS[.ffffff]`, UTC), which some engines refuse to parse
 * and others read as local time; this makes it ISO 8601 in UTC. Anything
 * else is returned untouched for `relativeTime` to judge.
 */
export function lakeInstant(text: string): string {
  return /^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}(\.\d+)?$/.test(text)
    ? `${text.replace(" ", "T")}Z`
    : text;
}

/** A state a delivery can be in, as the chip that says it. */
export type DeliveryTone = "positive" | "negative" | "brand";

/**
 * Why a kind was not delivered, in words: er-server's `FailureClass`. Each
 * says what happened and what to do; `access` is the one a customer meets
 * first, when the connection's role does not let this system write.
 */
const FAILURE_CLASSES: Readonly<Record<string, { label: string; detail: string }>> = {
  access: {
    label: "Access refused",
    detail:
      "The connection's role refused this system: it could not be assumed, or it may not write to the bucket. Check the role's trust policy and its permissions, then retry.",
  },
  transient: {
    label: "Network or service error",
    detail: "The bucket did not answer in time. A retry usually goes through.",
  },
  conflict: {
    label: "Key already taken",
    detail:
      "Another delivery's file already holds this key, and a delivered file is never overwritten.",
  },
  precondition: {
    label: "Cannot be delivered as set up",
    detail: "This run's results cannot be written with the destination's settings.",
  },
  internal: {
    label: "Stopped on our side",
    detail: "The delivery job stopped before it finished. Retry; the job's log says why.",
  },
};

/**
 * A failure class in words. A class this list has not met keeps its own
 * name and gains no invented meaning.
 */
export function failureReason(errorClass: string | null | undefined): {
  label: string;
  detail: string | null;
} {
  if (!errorClass) return { label: "Not delivered", detail: null };
  const known = FAILURE_CLASSES[errorClass];
  return known ?? { label: errorClass, detail: null };
}

/** What a destination's last delivery says, as a chip and the words beside it. */
export interface DeliverySummary {
  tone: DeliveryTone;
  /** The state, in one word: the chip. */
  label: string;
  /** Which results it concerns: "Golden records, lineage". */
  summary: string;
  /** For a failure, why: the first failed kind's class, in words. */
  reason: { label: string; detail: string | null } | null;
}

/** Where a kind sits in a destination's order (`RESULT_KINDS`); unknown last. */
function kindOrder(kind: string): number {
  const index = RESULT_KINDS.findIndex((k) => k.key === kind);
  return index < 0 ? RESULT_KINDS.length : index;
}

/** Kinds in a destination's order. er-server summarises them alphabetically. */
function inKindOrder(kinds: readonly string[]): string[] {
  return [...kinds].sort((a, b) => kindOrder(a) - kindOrder(b));
}

/**
 * A destination's last delivery in words, or `null` when it has delivered
 * nothing yet. `sent` means every kind arrived; `failed` that at least one
 * did not, with why; `queued` that a delivery job is on its way.
 */
export function deliverySummary(last: LastDelivery | null | undefined): DeliverySummary | null {
  if (!last) return null;
  const sent = inKindOrder(last.sent);
  if (last.state === "failed") {
    const failed = inKindOrder(last.failed.map((f) => f.kind));
    const classes = new Set(last.failed.map((f) => f.error_class ?? null));
    const first = last.failed[0]?.error_class ?? null;
    return {
      tone: "negative",
      label: "Failed",
      summary:
        sent.length > 0
          ? `${describeKinds(sent)} sent; ${describeKinds(failed).toLowerCase()} not`
          : `${describeKinds(failed)} not delivered`,
      reason:
        classes.size > 1
          ? { label: "Several reasons", detail: "Open the deliveries to read each one." }
          : failureReason(first),
    };
  }
  if (last.state === "queued") {
    return {
      tone: "brand",
      label: "Delivering",
      summary: sent.length > 0 ? `${describeKinds(sent)} sent so far` : "Under way",
      reason: null,
    };
  }
  return { tone: "positive", label: "Sent", summary: describeKinds(sent), reason: null };
}

/**
 * Whether any destination's delivery is still on its way — when the
 * Pipeline reads its bindings again sooner, so the outcome lands promptly.
 */
export function deliveryInFlight(bindings: readonly Binding[] | undefined): boolean {
  return (bindings ?? []).some((binding) => binding.last_delivery?.state === "queued");
}

/**
 * The one delivery action a destination offers a steward: retry the run that
 * failed (only its undelivered kinds are written again), or deliver the
 * latest succeeded run. `null` while a delivery is on its way.
 */
export function deliveryAction(
  last: LastDelivery | null | undefined,
): { label: string; body: { run_id?: string } } | null {
  if (last?.state === "queued") return null;
  if (last?.state === "failed") return { label: "Retry", body: { run_id: last.run_id } };
  return { label: "Deliver now", body: {} };
}

/** What first queued a delivery, in words (`after_run`, `schedule`, `manual`). */
export function deliveryTriggerLabel(trigger: string): string {
  if (trigger === "after_run") return "after the run";
  if (trigger === "schedule") return "on schedule";
  if (trigger === "manual") return "by hand";
  return trigger;
}

/** A file's size: "812 bytes", "2.4 KB", "18.1 MB". */
export function describeSize(bytes: number): string {
  if (bytes < 1024) return `${bytes.toLocaleString("en-US")} byte${bytes === 1 ? "" : "s"}`;
  const units = ["KB", "MB", "GB", "TB"];
  let value = bytes / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value.toFixed(1)} ${units[unit] ?? "TB"}`;
}

/** One run's rows of a destination's journal. */
export interface JournalRun {
  run_id: string;
  /** What queued the run's delivery first. */
  trigger: string;
  /** When the journal last changed for this run. */
  at: string;
  /** One row per result kind, in er-server's kind order. */
  rows: DeliveryRow[];
}

/**
 * A destination's journal — one row per kind per run, newest first — as one
 * entry per run, newest first, each with its kinds in the order a
 * destination lists them.
 */
export function journalRuns(rows: readonly DeliveryRow[]): JournalRun[] {
  const runs: JournalRun[] = [];
  for (const row of rows) {
    let run = runs.find((r) => r.run_id === row.run_id);
    if (!run) {
      run = { run_id: row.run_id, trigger: row.trigger, at: row.updated_at, rows: [] };
      runs.push(run);
    }
    run.rows.push(row);
    if (Date.parse(row.updated_at) > Date.parse(run.at)) run.at = row.updated_at;
  }
  for (const run of runs) run.rows.sort((a, b) => kindOrder(a.kind) - kindOrder(b.kind));
  return runs;
}
