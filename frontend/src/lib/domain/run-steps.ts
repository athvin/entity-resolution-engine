import type { ClusteringFacts, EntityChangeCount, TaskFacts } from "@/lib/domain/task-facts";

/**
 * What each step of a run does, and what it said it did, in words.
 *
 * Two kinds of sentence live here, and the difference is the point:
 *
 * - **What a step does** (`STEP_GUIDE`) is the same for every run: a fixed
 *   description of the task's body in `er-server/src/dags/tasks.rs`, written
 *   from the code, not from a design document.
 * - **What it did** (`stepResult`, `ledgerNotes`) is this run's: built only
 *   from the facts the ledger row reported (`task-facts.ts`) and the row's own
 *   stamps. Nothing here estimates, and a step that reported nothing says
 *   nothing rather than a guess.
 */

export interface StepGuide {
  /** What the step is called on the rail. */
  name: string;
  /** What its body does, in one or two plain sentences. */
  does: string;
}

const GUIDE: Record<string, StepGuide> = {
  reconcile_schema: {
    name: "Check schema",
    does: "Brings this dataset's tables up to the current schema before anything reads them. An additive change is applied; a breaking one stops the run here.",
  },
  init: {
    name: "Plan",
    does: "Plans the run: decides whether an incremental pass is safe or everything must be rebuilt, pins the model and the word-frequency snapshot it will score with, and notes the lake snapshot it starts from.",
  },
  ingest: {
    name: "Land",
    does: "Lands this run's deliveries. Each record is compared with the copy already held, so it counts as new, changed, unchanged or removed.",
  },
  standardize: {
    name: "Standardize",
    does: "Rebuilds the cleaned copy of every record that matching reads: emails tidied, phone numbers formatted, names and addresses normalised and known nicknames recognised, as your config sets out.",
  },
  match: {
    name: "Match",
    does: "Uses your blocking rules to find plausible pairs, so no record is compared with every other one, then scores each pair field by field with the active model. Pairs at or above your review threshold are kept with their evidence.",
  },
  reconcile: {
    name: "Cluster",
    does: "Turns scored pairs into entities. Pairs at or above auto-merge join, never-match rules keep records apart and always-match rules hold them together. Every entity created, merged, split or retired is recorded.",
  },
  golden: {
    name: "Golden records",
    does: "Builds one golden record per entity. Each field's value is chosen by your survivorship rules, and the source it came from is kept, so every value traces back to a record.",
  },
  assemble: {
    name: "Publish",
    does: "Publishes what the run produced: the review queue of close calls between your two thresholds, and the figures the dashboard and insights read.",
  },
  finish: {
    name: "Finish",
    does: "Closes the run, records the lake snapshot its results live at and counts what changed. It runs even after an earlier step fails, so a run never stays open.",
  },
  train: {
    name: "Train",
    does: "Learns from your records, and your labels when there are any, how much agreement on each field says about a match: an m and u probability for every comparison level, by expectation–maximisation.",
  },
  register_model: {
    name: "Save model",
    does: "Saves what training learned as a draft model version. It scores nothing until someone activates it.",
  },
  drain_actions: {
    name: "Collect decisions",
    does: "Picks up the decisions stewards staged (match, not a match, merge, unmerge) so this pass applies exactly those and no others.",
  },
  apply_staged: {
    name: "Apply decisions",
    does: "Writes those decisions into the lake as labels and match rules, which the clustering that follows obeys. It stops at the first one that fails and leaves the rest staged.",
  },
  settle_actions: {
    name: "Settle",
    does: "Marks each decision applied, and only once the whole pass has succeeded, so a failed pass leaves them staged for the next one.",
  },
  write_back_scan: {
    name: "Find changes",
    does: "Finds the entities these decisions changed, for systems subscribed to write-back events.",
  },
  emit_write_back: {
    name: "Notify",
    does: "Sends each change as a signed entity.write_back webhook event. It skips when nothing subscribes.",
  },
  maintain: {
    name: "Maintain",
    does: "Housekeeping: compacts small files and expires old snapshots so reads stay fast.",
  },
  profile: {
    name: "Profile",
    does: "Measures every column, how often it is filled, how many distinct values it holds and its common patterns, for the Profile page.",
  },
  export: {
    name: "Export",
    does: "Writes the requested results to a file pinned to one lake snapshot, ready to download.",
  },
  create_catalog: {
    name: "Create catalog",
    does: "Creates the catalog that will hold this dataset's tables.",
  },
  lake_init: {
    name: "Create tables",
    does: "Creates the dataset's lake tables at the current schema.",
  },
  activate: {
    name: "Activate",
    does: "Marks the dataset ready to take deliveries.",
  },
  extract: {
    name: "Pull",
    does: "Pulls the object's records from Salesforce through the Bulk API, reading only the mapped fields.",
  },
  advance_sf_cursor: {
    name: "Hand over",
    does: "Hands the pull over as a delivery and moves the watermark, so the next pull fetches only what changed.",
  },
  materialize_previews: {
    name: "Build previews",
    does: "Builds a merge preview for each entity whose records are duplicates in Salesforce, from one pinned snapshot of the results.",
  },
  publish_previews: {
    name: "Publish previews",
    does: "Publishes the previews for a person, or an approval rule, to decide.",
  },
};

/** `reconcile_schema` → "Reconcile schema", for a task this module does not know. */
function humanise(taskId: string): string {
  const words = taskId.replaceAll("_", " ").trim();
  return words.charAt(0).toUpperCase() + words.slice(1);
}

/**
 * The guide for one task. A task this module does not describe gets its own
 * name and no description, rather than an invented one.
 */
export function stepGuide(taskId: string): StepGuide {
  return GUIDE[taskId] ?? { name: humanise(taskId), does: "" };
}

/** Whether the module describes this task (the rest show their id, humanised). */
export function isDescribed(taskId: string): boolean {
  return taskId in GUIDE;
}

const REBUILD_REASONS: Record<string, string> = {
  std_version_bump: "the standardization rules were updated",
  survivorship_version_bump: "the survivorship rules were updated",
  correction_pass: "it is a correction pass",
  operator: "a full rebuild was asked for",
  lexicon_change: "the nickname list changed",
  ignore_words_change: "the ignored words changed",
};

const CHANGE_WORDS: Record<string, string> = {
  created: "new",
  merged: "merged",
  split: "split",
  retired: "retired",
  member_added: "gained records",
  member_removed: "lost records",
};

/** Plural-aware "3 deliveries" / "1 delivery". */
function counted(n: number, one: string, many: string): string {
  return `${n.toLocaleString("en-US")} ${n === 1 ? one : many}`;
}

/** `12 new · 3 merged · 1 split`, largest first, from `finish`'s counts. */
export function entityChangeLine(changes: readonly EntityChangeCount[]): string | null {
  const shown = [...changes]
    .filter((change) => change.n > 0)
    .sort((a, b) => b.n - a.n)
    .map(
      (change) =>
        `${change.n.toLocaleString("en-US")} ${CHANGE_WORDS[change.kind] ?? change.kind.replaceAll("_", " ")}`,
    );
  return shown.length > 0 ? shown.join(" · ") : null;
}

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${String(bytes)} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let value = bytes / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value.toFixed(value < 10 ? 1 : 0)} ${units[unit] ?? "TB"}`;
}

/** What one finished step reported: a few words for the rail, a sentence for its panel. */
export interface StepResult {
  short: string;
  long: string;
}

/**
 * Context a step's line can draw on beyond its own row: facts reported by a
 * later step of the same run, and the run row.
 */
export interface RunContext {
  /** `finish`'s entity counts, which describe what `reconcile` did. */
  entityChanges?: readonly EntityChangeCount[] | undefined;
  /** The run row's pairs at or above auto-merge (`RunItem.auto_merged_pairs`). */
  autoMergedPairs?: number | null | undefined;
}

/**
 * What one step reported, or `null` when it reported nothing worth a line.
 *
 * Only finished steps have a result; the caller passes facts only for them.
 * A step whose body found nothing to do (`outcome: no_op`) says so.
 */
/**
 * Cluster's line: the partition it produced, the links it cut to keep
 * never-match pairs apart, and — once the run finished — what changed. Either
 * half stands alone: a run before #1526 has only the changes, and a run still
 * going has only the partition.
 */
function clusterResult(
  clustering: ClusteringFacts | undefined,
  changes: readonly EntityChangeCount[] | undefined,
): StepResult | null {
  const changeLine = changes ? entityChangeLine(changes) : null;
  const parts: string[] = [];
  if (clustering) {
    parts.push(
      `Grouped ${counted(clustering.records, "record", "records")} into ${counted(clustering.entities, "entity", "entities")}${
        typeof clustering.multiRecordEntities === "number"
          ? `; ${counted(clustering.multiRecordEntities, "holds", "hold")} more than one record`
          : ""
      }.`,
    );
    if (typeof clustering.linksCut === "number" && clustering.linksCut > 0) {
      parts.push(
        `${counted(clustering.linksCut, "link was", "links were")} cut to keep never-match pairs apart.`,
      );
    }
    if (typeof clustering.neverUnsatisfiable === "number" && clustering.neverUnsatisfiable > 0) {
      parts.push(
        `${counted(clustering.neverUnsatisfiable, "never-match pair", "never-match pairs")} could only be separated through a protected record, so ${clustering.neverUnsatisfiable === 1 ? "it is" : "they are"} in review instead.`,
      );
    }
  }
  if (changeLine) parts.push(`Entities this run changed: ${changeLine}.`);
  if (parts.length === 0) return null;
  return {
    short: changeLine ?? (clustering ? counted(clustering.entities, "entity", "entities") : ""),
    long: parts.join(" "),
  };
}

export function stepResult(
  taskId: string,
  facts: TaskFacts,
  outcome: string | null | undefined,
  run: RunContext = {},
): StepResult | null {
  if (outcome === "no_op") {
    return taskId === "ingest"
      ? { short: "Nothing new", long: "There was nothing new to land: no delivery was waiting." }
      : { short: "Nothing to do", long: "This step found nothing to do, which counts as success." };
  }
  switch (taskId) {
    case "init": {
      const parts: string[] = [];
      let short: string | null = null;
      if (facts.promoted) {
        short = "Full rebuild";
        parts.push(
          "Asked for an incremental pass and promoted to a full rebuild, because something it depends on (the config, the model or the standardization) changed since the last run.",
        );
      } else if (facts.mode === "full") {
        short = "Full rebuild";
        const reason = facts.rebuildReason ? REBUILD_REASONS[facts.rebuildReason] : undefined;
        parts.push(
          reason ? `A full rebuild, because ${reason}.` : "A full rebuild of every record.",
        );
      } else if (facts.mode === "incremental") {
        short = "Incremental";
        parts.push("An incremental pass: only what the new deliveries touch is redone.");
      }
      // A full rebuild re-reads the whole corpus and plans no new delivery;
      // "It planned 0 deliveries" would read as a run that did nothing.
      if (typeof facts.deliveries === "number" && facts.deliveries > 0) {
        parts.push(`It planned ${counted(facts.deliveries, "delivery", "deliveries")}.`);
      }
      if (typeof facts.members === "number" && facts.members > 1) {
        parts.push(`${String(facts.members)} models score together, as an ensemble.`);
      }
      if (short === null && parts.length === 0) return null;
      return {
        short: short ?? counted(facts.deliveries ?? 0, "delivery", "deliveries"),
        long: parts.join(" "),
      };
    }
    case "ingest":
      return typeof facts.deliveries === "number"
        ? {
            short: counted(facts.deliveries, "delivery", "deliveries"),
            long: `Landed ${counted(facts.deliveries, "delivery", "deliveries")}. The Sources page shows what each one held: new, changed, unchanged and removed records.`,
          }
        : null;
    case "standardize":
      return typeof facts.cleanedRecords === "number"
        ? {
            short: counted(facts.cleanedRecords, "record", "records"),
            long: `The cleaned copy now holds ${counted(facts.cleanedRecords, "record", "records")}, each in the form your config sets out. Matching reads this copy, never the raw one.`,
          }
        : null;
    case "match": {
      // The step's own count first; the run row's, read later, for runs that
      // predate it.
      const toMerge = facts.pairsAutoMerge ?? run.autoMergedPairs;
      if (typeof toMerge !== "number") return null;
      const kept =
        typeof facts.pairsStored === "number"
          ? `It kept ${counted(facts.pairsStored, "pair", "pairs")} at or above your review threshold, with their evidence. `
          : "";
      return {
        short: `${toMerge.toLocaleString("en-US")} to merge`,
        long: `${kept}${counted(toMerge, "pair", "pairs")} scored at or above your auto-merge threshold, so clustering joins them without asking. Pairs between your two thresholds go to review.`,
      };
    }
    case "reconcile":
      return clusterResult(facts.clustering, run.entityChanges);
    case "golden":
      return typeof facts.goldenRecords === "number"
        ? {
            // The station is already labelled "Golden records"; the short line
            // has a station's width, and the full sentence is in the panel.
            short: `${facts.goldenRecords.toLocaleString("en-US")} built`,
            long: `Built ${counted(facts.goldenRecords, "golden record", "golden records")}, one per entity, each value chosen by your survivorship rules.`,
          }
        : null;
    case "assemble":
      return typeof facts.openReviews === "number"
        ? {
            short: `${facts.openReviews.toLocaleString("en-US")} to review`,
            long:
              facts.openReviews === 0
                ? "Published the results. No pair is waiting for review."
                : `Published the results. ${counted(facts.openReviews, "pair waits", "pairs wait")} for a person in the review queue.`,
          }
        : null;
    case "train": {
      const t = facts.training;
      if (!t) return null;
      if (t.converged === false) {
        const n = t.notConverged.length;
        return {
          short: n > 0 ? `${String(n)} unsettled` : "Did not settle",
          long:
            n > 0
              ? `Training stopped at its iteration cap before ${counted(n, "blocking rule", "blocking rules")} settled (${t.notConverged.join(", ")}). The model is still usable; those rules' pairs are too few or too uneven to pin down.`
              : "Training stopped at its iteration cap before every rule settled. The model is still usable.",
        };
      }
      if (t.converged === true) {
        return {
          short: "Converged",
          long:
            typeof t.maxIterations === "number"
              ? `Every rule settled, the slowest within ${counted(t.maxIterations, "iteration", "iterations")}.`
              : "Every rule settled.",
        };
      }
      return null;
    }
    case "drain_actions":
      return typeof facts.drained === "number"
        ? {
            short: counted(facts.drained, "decision", "decisions"),
            long: `Picked up ${counted(facts.drained, "staged decision", "staged decisions")}.`,
          }
        : null;
    case "apply_staged":
      return typeof facts.applied === "number"
        ? {
            short: `${facts.applied.toLocaleString("en-US")} applied`,
            long: `Wrote ${counted(facts.applied, "decision", "decisions")} into the lake.`,
          }
        : null;
    case "write_back_scan":
      return typeof facts.writeBack === "number"
        ? {
            short: `${facts.writeBack.toLocaleString("en-US")} changed`,
            long: `${counted(facts.writeBack, "entity", "entities")} changed for write-back subscribers.`,
          }
        : null;
    case "profile":
      return typeof facts.columnsProfiled === "number"
        ? {
            short: counted(facts.columnsProfiled, "column", "columns"),
            long: [
              `Profiled ${counted(facts.columnsProfiled, "column", "columns")}`,
              typeof facts.rowsRead === "number"
                ? ` over ${counted(facts.rowsRead, "row", "rows")}`
                : "",
              typeof facts.findings === "number"
                ? `, with ${counted(facts.findings, "finding", "findings")}.`
                : ".",
            ].join(""),
          }
        : null;
    case "export":
      return typeof facts.rows === "number"
        ? {
            short: counted(facts.rows, "row", "rows"),
            long: `Wrote ${counted(facts.rows, "row", "rows")}${typeof facts.bytes === "number" ? ` (${formatBytes(facts.bytes)})` : ""}.`,
          }
        : null;
    case "materialize_previews":
      return typeof facts.previews === "number"
        ? {
            short: counted(facts.previews, "preview", "previews"),
            long: `Built ${counted(facts.previews, "merge preview", "merge previews")}${typeof facts.excluded === "number" && facts.excluded > 0 ? `; ${counted(facts.excluded, "entity was", "entities were")} left out by policy` : ""}.`,
          }
        : null;
    default:
      return null;
  }
}

/** "48s", "3m 05s", "1h 02m", from milliseconds. */
export function spanWords(ms: number): string {
  const seconds = Math.round(ms / 1000);
  if (seconds < 60) return `${String(seconds)}s`;
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `${String(minutes)}m ${String(seconds % 60).padStart(2, "0")}s`;
  return `${String(Math.floor(minutes / 60))}h ${String(minutes % 60).padStart(2, "0")}m`;
}

/** The ledger columns `ledgerNotes` reads. */
export interface LedgerStamps {
  state: string;
  try_number: number;
  max_tries: number;
  resource_class: string | null;
  escalated_from?: string | null;
  termination_reason?: string | null;
  scheduled_at?: string | null;
  queued_at?: string | null;
  started_at: string | null;
  finished_at: string | null;
}

/** Below this, the wait before a step started is not worth a sentence. */
const WAIT_WORTH_SAYING_MS = 5_000;

function between(from: string | null | undefined, to: string | null | undefined): number | null {
  if (typeof from !== "string" || typeof to !== "string") return null;
  const ms = Date.parse(to) - Date.parse(from);
  return Number.isFinite(ms) && ms >= 0 ? ms : null;
}

/**
 * The facts about how a step ran, from the ledger's own columns: how long it
 * waited and ran, whether it is a retry and why, and what stopped it.
 */
export function ledgerNotes(task: LedgerStamps): string[] {
  const notes: string[] = [];
  const ready = task.scheduled_at ?? task.queued_at;
  const waited = between(ready, task.started_at);
  if (waited !== null && waited >= WAIT_WORTH_SAYING_MS) {
    notes.push(`Waited ${spanWords(waited)} to start once it was ready.`);
  }
  const ran = between(task.started_at, task.finished_at);
  if (ran !== null) notes.push(`Ran for ${spanWords(ran)}.`);
  if (task.try_number > 1) {
    notes.push(
      task.escalated_from && task.resource_class
        ? `Try ${String(task.try_number)} of ${String(task.max_tries)}: the try before ran out of memory at size ${task.escalated_from}, so this one ran at size ${task.resource_class}.`
        : `Try ${String(task.try_number)} of ${String(task.max_tries)}.`,
    );
  }
  if (task.termination_reason) notes.push(`The platform reported: ${task.termination_reason}.`);
  return notes;
}
