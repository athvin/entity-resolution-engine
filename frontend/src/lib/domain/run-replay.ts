import { isLiveTry } from "@/lib/domain/pipeline";
import type { TaskRow } from "@/lib/query/hooks";

/**
 * Replaying a finished run's ledger, on the reader's request.
 *
 * A finished run opens still (motion.md, "Seen while watching"), so a reader
 * who was not there never sees it move. Replay is the one way to: a button
 * they press, which plays the ledger back step by step at a compressed clock.
 *
 * It stays honest the same way the live rail does. It shows only states the
 * ledger recorded, in the order the steps recorded starting, and each step
 * lands on exactly the row the server holds: its own state, duration and
 * result. The only thing invented is the clock, and the page says so ("the
 * recorded 3m 05s, in 6s"). Nothing is replayed for a step with no stamps:
 * a step that never started joins at the end, as it finally stood.
 */

export interface ReplayStep {
  /** The ledger row's id. */
  id: string;
  startMs: number;
  endMs: number;
}

export interface ReplayPlan {
  steps: ReplayStep[];
  /** When the last step lands, in replay milliseconds. */
  totalMs: number;
  /** The run's own length, first start to last finish, in milliseconds. */
  recordedMs: number;
}

/** The replay's length: long enough to read each step, short enough to watch. */
const BUDGET_MS = { perStep: 650, min: 2_400, max: 7_000 } as const;
/** No step is shorter than this, however quick it really was. */
const MIN_STEP_MS = 260;

function stamp(value: string | null | undefined): number | null {
  if (typeof value !== "string") return null;
  const ms = Date.parse(value);
  return Number.isFinite(ms) ? ms : null;
}

/**
 * The replay's schedule, or `null` when the ledger holds nothing to replay
 * (no live step with both stamps).
 *
 * Each step's share of the budget grows with the square root of its recorded
 * length, so a forty-minute match is visibly the long one without leaving the
 * one-second steps a blink each.
 */
export function replayPlan(tasks: readonly TaskRow[]): ReplayPlan | null {
  const timed = tasks
    .map((task, index) => ({
      task,
      index,
      start: stamp(task.started_at),
      end: stamp(task.finished_at),
    }))
    .filter(
      (row): row is { task: TaskRow; index: number; start: number; end: number } =>
        isLiveTry(row.task) && row.start !== null && row.end !== null && row.end >= row.start,
    )
    .sort((a, b) => a.start - b.start || a.index - b.index);
  if (timed.length === 0) return null;

  const budget = Math.min(BUDGET_MS.max, Math.max(BUDGET_MS.min, timed.length * BUDGET_MS.perStep));
  const weights = timed.map((row) => Math.sqrt((row.end - row.start) / 1000 + 1));
  const total = weights.reduce((sum, weight) => sum + weight, 0);
  let at = 0;
  const steps = timed.map((row, i) => {
    const length = Math.max(MIN_STEP_MS, Math.round((budget * (weights[i] ?? 1)) / total));
    const step = { id: row.task.id, startMs: at, endMs: at + length };
    at += length;
    return step;
  });
  const first = Math.min(...timed.map((row) => row.start));
  const last = Math.max(...timed.map((row) => row.end));
  return { steps, totalMs: at, recordedMs: last - first };
}

/**
 * The ledger as it stood `ms` into the replay: a step not yet reached is
 * waiting with no stamps and no facts, the step being replayed is running,
 * and a step the replay has passed is its recorded row, untouched. Steps the
 * plan does not time (never started) stand as recorded once the replay ends.
 */
export function replayAt(tasks: readonly TaskRow[], plan: ReplayPlan, ms: number): TaskRow[] {
  const byId = new Map(plan.steps.map((step) => [step.id, step]));
  return tasks.map((task) => {
    const step = byId.get(task.id);
    if (!step) {
      return ms >= plan.totalMs || !isLiveTry(task) ? task : waiting(task);
    }
    if (ms >= step.endMs) return task;
    if (ms >= step.startMs) {
      return { ...waiting(task), state: "running", started_at: task.started_at };
    }
    return waiting(task);
  });
}

function waiting(task: TaskRow): TaskRow {
  return {
    ...task,
    state: "none",
    started_at: null,
    finished_at: null,
    error_class: null,
    error_detail: null,
    outcome: null,
    facts: {},
  };
}

/** The replay boundaries after `ms`, in order: when the next re-render is due. */
export function nextBoundary(plan: ReplayPlan, ms: number): number | null {
  let next: number | null = null;
  for (const step of plan.steps) {
    for (const edge of [step.startMs, step.endMs]) {
      if (edge > ms && (next === null || edge < next)) next = edge;
    }
  }
  return next;
}
