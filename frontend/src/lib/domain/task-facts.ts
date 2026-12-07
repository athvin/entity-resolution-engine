/**
 * What one task of a run reported about its own work, read out of the ledger
 * row the server serves (`GET …/jobs/{job_id}/tasks`, `TaskInstanceWire`).
 *
 * Every task already writes `counters` at finish and a durable `output`
 * (`er-server/src/dags/tasks.rs`): `init` its run plan, `finish` the entity
 * changes it counted, `train` whether EM settled. The run page used to drop
 * both and draw a name and a duration, so a run never said what it did.
 *
 * **This is an allowlist, and it runs in the BFF.** The raw row is not safe to
 * hand a viewer's browser whole: `input` is the work order, and
 * `apply_corrections`' outputs carry staged steward payloads and golden
 * records (`plans.rs`, `DrainedActions.actions`, `WriteBackEntity.master`),
 * while the route is viewer-level. So the route narrows each row to the
 * columns the page draws plus the named facts below, each type-checked, and
 * nothing else crosses. A key this module does not name is dropped, never
 * passed through, and a value of the wrong type is dropped rather than
 * coerced. The UI imports only the types.
 */

/** One kind of entity change and how many the run made, from `finish`. */
export interface EntityChangeCount {
  /** The reconciler's event type with any `entity.` prefix removed: `created`, `merged`, … */
  kind: string;
  n: number;
}

/** One field's share of the evidence a full agreement carries, from `train`. */
export interface FieldBits {
  field: string;
  bits: number;
}

/**
 * How one EM session settled: the largest parameter change after each step,
 * the number its stopping rule compares with the tolerance (#1526).
 */
export interface ConvergenceTrace {
  /** The session's blocking rule. */
  rule: string;
  changes: number[];
}

/** What `reconcile` did with the scored pairs (#1526). */
export interface ClusteringFacts {
  /** Records placed in an entity. */
  records: number;
  entities: number;
  /** Entities holding more than one record: the duplicates found. */
  multiRecordEntities: number | null;
  /** Links clustered: auto-merge pairs plus always-match rules, after every cut. */
  links: number | null;
  /** Links removed so no never-match pair ends up in one entity. */
  linksCut: number | null;
  /** Never-match pairs only separable through a protected record, sent to review. */
  neverUnsatisfiable: number | null;
}

/** What a training pass reported (`train`'s counters, `TrainReport`). */
export interface TrainingFacts {
  labelsUsed: number | null;
  sessions: number | null;
  converged: boolean | null;
  maxIterations: number | null;
  /** Blocking rules whose EM session hit the cap without settling. */
  notConverged: string[];
  /** Levels scored from a built-in default, as `comparison / level (m and u)`. */
  levelsDefaulted: string[];
  fullAgreementBits: number | null;
  bitsPerField: FieldBits[];
  /** The measured scale is over twice, or under half, what a compiled model assumes. */
  scaleDiverges: boolean | null;
  /** Each session's step-by-step settling, for a sparkline; empty before #1526. */
  convergence: ConvergenceTrace[];
}

/**
 * The named facts one task can report. Every field is optional: a task
 * reports only its own, and a run that predates a counter simply lacks it.
 */
export interface TaskFacts {
  /** `init`: the mode the run actually ran in. */
  mode?: string;
  /** `init`: why it rebuilt everything, when it did (`runs.rebuild_reason`). */
  rebuildReason?: string;
  /** `init`: asked for incremental, promoted to full because its inputs changed. */
  promoted?: boolean;
  /** `init`, `ingest`: deliveries this run took in. */
  deliveries?: number;
  /** `init`, `match`: models scoring together (an ensemble when above one). */
  members?: number;
  /** `standardize`: records in the cleaned copy matching reads. */
  cleanedRecords?: number;
  /** `match`: this run's pairs kept with their evidence (at or above review). */
  pairsStored?: number;
  /** `match`: of those, the pairs at or above auto-merge. */
  pairsAutoMerge?: number;
  /** `reconcile`: the partition it produced and the links it cut. */
  clustering?: ClusteringFacts;
  /** `golden`: golden records, one per entity. */
  goldenRecords?: number;
  /** `assemble`: pairs left waiting in the review queue. */
  openReviews?: number;
  /** `finish`: entity changes this run made, by kind. */
  entityChanges?: EntityChangeCount[];
  /** `drain_actions`: staged steward decisions picked up. */
  drained?: number;
  /** `apply_staged`: decisions written into the lake. */
  applied?: number;
  /** `write_back_scan`: entities whose change goes out as `entity.write_back`. */
  writeBack?: number;
  /** `train`. */
  training?: TrainingFacts;
  /** `profile`. */
  columnsProfiled?: number;
  rowsRead?: number;
  findings?: number;
  /** `export`. */
  rows?: number;
  bytes?: number;
  /** `materialize_previews`. */
  previews?: number;
  affected?: number;
  excluded?: number;
}

/** One try of one task, narrowed to what the run page draws. */
export interface LedgerTask {
  id: string;
  task_id: string;
  /** `pod` or `control`: where the body ran. */
  kind: string;
  state: string;
  try_number: number;
  /** `null` once the try is archived; `true` for the current one. */
  live: boolean | null;
  archived_reason: string | null;
  error_class: string | null;
  error_detail: string | null;
  resource_class: string | null;
  /** The class of an out-of-memory predecessor try, when this one was escalated. */
  escalated_from: string | null;
  launches: number;
  max_tries: number;
  /** `no_op` when the task found nothing to do (exit 10, a success). */
  outcome: string | null;
  /** Platform evidence for a stopped pod: `OOMKilled`, `Evicted`, … */
  termination_reason: string | null;
  scheduled_at: string | null;
  queued_at: string | null;
  started_at: string | null;
  finished_at: string | null;
  facts: TaskFacts;
}

/** Longest list and string a fact may carry: names, never payloads. */
const MAX_LIST = 24;
const MAX_TEXT = 160;
/** Most points a convergence trace keeps: more than a sparkline can draw. */
const MAX_POINTS = 200;

function record(value: unknown): Record<string, unknown> | null {
  return typeof value === "object" && value !== null && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null;
}

function count(value: unknown): number | undefined {
  return typeof value === "number" && Number.isFinite(value) && value >= 0 ? value : undefined;
}

function text(value: unknown): string | undefined {
  return typeof value === "string" && value.length > 0 ? value.slice(0, MAX_TEXT) : undefined;
}

function flag(value: unknown): boolean | undefined {
  return typeof value === "boolean" ? value : undefined;
}

function names(value: unknown): string[] {
  if (!Array.isArray(value)) return [];
  return value
    .map(text)
    .filter((name): name is string => name !== undefined)
    .slice(0, MAX_LIST);
}

function nullableText(value: unknown): string | null {
  return text(value) ?? null;
}

/** `"email 12.7 bits"` → `{ field: "email", bits: 12.7 }`, as `train` writes it (er-cli). */
export function parseFieldBits(line: string): FieldBits | null {
  const match = /^(.+?)\s+(-?\d+(?:\.\d+)?)\s+bits$/.exec(line.trim());
  if (!match?.[1] || match[2] === undefined) return null;
  const bits = Number(match[2]);
  return Number.isFinite(bits) ? { field: match[1], bits } : null;
}

/** A plan output's document: `{ plan: <name>, doc: {…} }` (`er-dag`, `Plan`). */
function planDoc(output: unknown, name: string): Record<string, unknown> | null {
  const outer = record(output);
  if (outer?.plan !== name) return null;
  return record(outer.doc);
}

function convergence(value: unknown): ConvergenceTrace[] {
  if (!Array.isArray(value)) return [];
  return value
    .map((entry) => {
      const row = record(entry);
      const rule = text(row?.rule);
      if (rule === undefined || !Array.isArray(row?.changes)) return null;
      const changes = row.changes
        .map(count)
        .filter((change): change is number => change !== undefined)
        .slice(0, MAX_POINTS);
      return { rule, changes };
    })
    .filter((trace): trace is ConvergenceTrace => trace !== null)
    .slice(0, MAX_LIST);
}

function clustering(counters: Record<string, unknown>): ClusteringFacts | undefined {
  const records = count(counters.records);
  const entities = count(counters.entities);
  if (records === undefined || entities === undefined) return undefined;
  return {
    records,
    entities,
    multiRecordEntities: count(counters.multi_record_entities) ?? null,
    links: count(counters.links) ?? null,
    linksCut: count(counters.links_cut) ?? null,
    neverUnsatisfiable: count(counters.never_unsatisfiable) ?? null,
  };
}

function training(counters: Record<string, unknown>): TrainingFacts | undefined {
  // `em_sessions` is the counter every training report carries; without it
  // this is not a training ledger row, whatever its task id.
  if (count(counters.em_sessions) === undefined) return undefined;
  return {
    labelsUsed: count(counters.labels_used) ?? null,
    sessions: count(counters.em_sessions) ?? null,
    converged: flag(counters.em_converged) ?? null,
    maxIterations: count(counters.em_max_iterations) ?? null,
    notConverged: names(counters.em_not_converged),
    levelsDefaulted: names(counters.levels_defaulted),
    fullAgreementBits: count(counters.full_agreement_bits) ?? null,
    bitsPerField: names(counters.bits_per_field)
      .map(parseFieldBits)
      .filter((line): line is FieldBits => line !== null),
    scaleDiverges: flag(counters.assumed_scale_diverges) ?? null,
    convergence: convergence(counters.em_convergence),
  };
}

function entityChanges(output: unknown): EntityChangeCount[] | undefined {
  const doc = planDoc(output, "finish_report");
  if (!doc || !Array.isArray(doc.entity_counts)) return undefined;
  return doc.entity_counts
    .map((row) => {
      const entry = record(row);
      const kind = text(entry?.event_type)?.replace(/^entity\./, "");
      const n = count(entry?.n);
      return kind !== undefined && n !== undefined ? { kind, n } : null;
    })
    .filter((row): row is EntityChangeCount => row !== null)
    .slice(0, MAX_LIST);
}

/**
 * The named facts in one task's counters and output, by task id. Only the
 * facts that task is known to report are read, so a counter that happens to
 * share a name with another task's never lands on the wrong station.
 */
export function taskFacts(taskId: string, counters: unknown, output: unknown): TaskFacts {
  const c = record(counters) ?? {};
  const facts: TaskFacts = {};
  const set = <K extends keyof TaskFacts>(key: K, value: TaskFacts[K] | undefined) => {
    if (value !== undefined) facts[key] = value;
  };
  switch (taskId) {
    case "init": {
      const plan = planDoc(output, "run_plan");
      set("mode", text(plan?.mode));
      set("rebuildReason", text(plan?.rebuild_reason));
      set("promoted", flag(c.promoted));
      set("deliveries", count(c.deliveries));
      set("members", count(c.members));
      break;
    }
    case "ingest":
      set("deliveries", count(c.deliveries));
      break;
    case "standardize":
      set("cleanedRecords", count(c.rows));
      break;
    case "match":
      set("members", count(c.members));
      set("pairsStored", count(c.pairs_stored));
      set("pairsAutoMerge", count(c.pairs_auto_merge));
      break;
    case "reconcile":
      set("clustering", clustering(c));
      break;
    case "golden":
      set("goldenRecords", count(c.golden_records));
      break;
    case "assemble":
      set("openReviews", count(c.open_reviews));
      break;
    case "finish":
      set("entityChanges", entityChanges(output));
      break;
    case "drain_actions":
      set("drained", count(c.drained));
      break;
    case "apply_staged":
      set("applied", count(c.applied));
      break;
    case "write_back_scan":
      set("writeBack", count(c.write_back));
      break;
    case "train":
      set("training", training(c));
      break;
    case "profile":
      set("columnsProfiled", count(c.columns_profiled));
      set("rowsRead", count(c.rows_read));
      set("findings", count(c.findings));
      break;
    case "export":
      set("rows", count(c.rows));
      set("bytes", count(c.bytes));
      break;
    case "materialize_previews":
      set("previews", count(c.previews));
      set("affected", count(c.affected));
      set("excluded", count(c.excluded));
      break;
  }
  return facts;
}

function timestamp(value: unknown): string | null {
  return typeof value === "string" && !Number.isNaN(Date.parse(value)) ? value : null;
}

function int(value: unknown, fallback: number): number {
  return typeof value === "number" && Number.isFinite(value) ? value : fallback;
}

/**
 * One raw ledger row, narrowed. `null` for a row without the identity the
 * page keys on, which is dropped rather than drawn as a blank station.
 */
export function narrowTask(raw: unknown): LedgerTask | null {
  const row = record(raw);
  const id = text(row?.id);
  const taskId = text(row?.task_id);
  const state = text(row?.state);
  if (!row || !id || !taskId || !state) return null;
  return {
    id,
    task_id: taskId,
    kind: text(row.kind) ?? "pod",
    state,
    try_number: int(row.try_number, 1),
    live: typeof row.live === "boolean" ? row.live : null,
    archived_reason: nullableText(row.archived_reason),
    error_class: nullableText(row.error_class),
    // The server already truncates this to 2,000 characters and documents it
    // as the API's failure reason (`error_detail`, #545); it is the one
    // free-text field passed on, and only as text.
    error_detail: typeof row.error_detail === "string" ? row.error_detail.slice(0, 2_000) : null,
    resource_class: nullableText(row.resource_class),
    escalated_from: nullableText(row.escalated_from),
    launches: int(row.launches, 0),
    max_tries: int(row.max_tries, 1),
    outcome: nullableText(row.outcome),
    termination_reason: nullableText(row.termination_reason),
    scheduled_at: timestamp(row.scheduled_at),
    queued_at: timestamp(row.queued_at),
    started_at: timestamp(row.started_at),
    finished_at: timestamp(row.finished_at),
    facts: taskFacts(taskId, row.counters, row.output),
  };
}

/** A whole ledger response (`{ tasks: [...] }`), narrowed row by row. */
export function narrowLedger(raw: unknown): { tasks: LedgerTask[] } {
  const tasks = record(raw)?.tasks;
  if (!Array.isArray(tasks)) return { tasks: [] };
  return {
    tasks: tasks.map(narrowTask).filter((task): task is LedgerTask => task !== null),
  };
}
