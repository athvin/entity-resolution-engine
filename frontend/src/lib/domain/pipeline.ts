import type { TaskRow } from "@/lib/query/hooks";
import { stepGuide, stepResult, type RunContext, type StepResult } from "@/lib/domain/run-steps";

/**
 * A run's task ledger as a line of stations: what the run page's rail draws.
 *
 * The ledger is the honest source for this, and the only one. er-server writes
 * one row per task of the job's compiled graph in a single transaction when it
 * plans the job at dispatch (`taskpg::plan`), every row starting at `none`, and
 * serves them in `seq` order. So the stations not yet reached are real rows,
 * not padding, and a job that is still queued has no rows at all. Nothing here
 * invents a step, a duration or a percentage: a station is one live try, and
 * everything it says comes from that row.
 */

/**
 * Whether a ledger row is the current try of its task.
 *
 * The server writes `live = TRUE` on the current try and NULL once a try is
 * archived (`entities/task_instance/entity.yaml`); it never writes FALSE. Every
 * reader used to test `live !== false`, which let archived tries (NULL) through
 * as extra stations — a retried run drew one "Finish" per try, and read
 * `finish`'s counts off an archived row. The mock only ever served `true`, so
 * no mock-backed test could see it; a real dev ledger did (#1558).
 */
export function isLiveTry(task: Pick<TaskRow, "live">): boolean {
  return task.live === true;
}

/** How a station looks. Several ledger states share a look; the words differ. */
export type StationLook = "waiting" | "running" | "done" | "failed" | "skipped" | "stopped";

export interface Station {
  /** The task's id in the compiled graph, e.g. `standardize`. */
  id: string;
  /** The id, humanised: `reconcile_schema` reads "Reconcile schema". */
  label: string;
  /** The ledger state, verbatim. */
  state: string;
  look: StationLook;
  /** What the station says under its name: a duration, or the state in words. */
  status: string;
  /**
   * What the step reported about its own work, once it has finished
   * (`run-steps.ts`): `null` while it has not, and for a step that reports
   * nothing.
   */
  result: StepResult | null;
  /** The ledger row this station draws, for its detail panel. */
  task: TaskRow;
}

/**
 * The ledger's closed state set (`entities/task_instance/entity.yaml`), each
 * with its look and its words. A state missing from this table renders as its
 * own name on a waiting station rather than being guessed at.
 */
const STATES: Record<string, { look: StationLook; words: string }> = {
  none: { look: "waiting", words: "Waiting" },
  scheduled: { look: "waiting", words: "Scheduled" },
  queued: { look: "waiting", words: "Queued" },
  running: { look: "running", words: "Running" },
  restarting: { look: "running", words: "Restarting" },
  up_for_retry: { look: "running", words: "Retrying" },
  canceling: { look: "running", words: "Stopping" },
  succeeded: { look: "done", words: "Done" },
  skipped: { look: "skipped", words: "Skipped" },
  upstream_skipped: { look: "skipped", words: "Skipped, as an earlier step was" },
  failed: { look: "failed", words: "Failed" },
  timed_out: { look: "failed", words: "Timed out" },
  upstream_failed: { look: "failed", words: "Did not run: an earlier step failed" },
  canceled: { look: "stopped", words: "Canceled" },
};

/**
 * A station's name: the step's plain name where `run-steps.ts` describes it
 * ("Plan" for `init`, "Cluster" for `reconcile`), else its id humanised
 * (`reconcile_schema` would read "Reconcile schema").
 */
export function stationLabel(taskId: string): string {
  return stepGuide(taskId).name;
}

/**
 * How long a finished try took, from the ledger's own stamps: "42s", "3m 05s".
 * `null` when either stamp is missing or they disagree, which is the honest
 * answer for a try that has not finished.
 */
export function tryDuration(task: Pick<TaskRow, "started_at" | "finished_at">): string | null {
  if (typeof task.started_at !== "string" || typeof task.finished_at !== "string") return null;
  const seconds = Math.round((Date.parse(task.finished_at) - Date.parse(task.started_at)) / 1000);
  if (!Number.isFinite(seconds) || seconds < 0) return null;
  if (seconds < 60) return `${String(seconds)}s`;
  const minutes = Math.floor(seconds / 60);
  return `${String(minutes)}m ${String(seconds % 60).padStart(2, "0")}s`;
}

/**
 * One station per task, from the live try of each, in the order served.
 *
 * `run` carries what the run row knows that no task row does (the pairs at or
 * above auto-merge). The entity changes `finish` counted are read from the
 * same ledger and given to the clustering station, because that is the step
 * that made them.
 */
export function stations(
  tasks: readonly TaskRow[],
  run: Pick<RunContext, "autoMergedPairs"> = {},
): Station[] {
  const finish = tasks.find((task) => task.task_id === "finish" && isLiveTry(task));
  const context: RunContext = {
    ...run,
    entityChanges: finish?.state === "succeeded" ? finish.facts?.entityChanges : undefined,
  };
  return tasks.filter(isLiveTry).map((task) => {
    const known = STATES[task.state];
    const look = known?.look ?? "waiting";
    let status = known?.words ?? task.state.replaceAll("_", " ");
    if (look === "done") status = tryDuration(task) ?? status;
    // A retry is the same station on a later try, never a step backwards:
    // say which try, so a station that was running and runs again reads as
    // a retry rather than as the run going round twice.
    if (task.try_number > 1 && (look === "running" || look === "waiting")) {
      status = `${status}, try ${String(task.try_number)} of ${String(task.max_tries)}`;
    }
    if (look === "failed" && task.error_class) {
      status = `${status}: ${task.error_class.replaceAll("_", " ")}`;
    }
    return {
      id: task.task_id,
      label: stationLabel(task.task_id),
      state: task.state,
      look,
      status,
      result:
        look === "done" ? stepResult(task.task_id, task.facts ?? {}, task.outcome, context) : null,
      task,
    };
  });
}

/**
 * The one line under the rail: where the run is, in words.
 *
 * `jobState` decides the cases the ledger cannot: a queued job has no rows
 * yet, and a finished job's last row may lag the job by one poll.
 */
export function railSummary(list: readonly Station[], jobState: string): string {
  if (list.length === 0) {
    return jobState === "queued" || jobState === "dispatching"
      ? "Queued. Its steps appear when it starts."
      : "This job reports no steps.";
  }
  const done = list.filter((station) => station.look === "done").length;
  const failed = list.find((station) => station.look === "failed");
  if (failed) return `Stopped at ${failed.label.toLowerCase()}. ${failed.status}.`;
  if (jobState === "canceled")
    return `Canceled after ${String(done)} of ${String(list.length)} steps.`;
  if (done === list.length) return `All ${String(list.length)} steps done.`;
  const current = list.find((station) => station.look === "running");
  const position = `${String(done)} of ${String(list.length)} steps done`;
  return current
    ? `${position}. ${current.label}: ${current.status.toLowerCase()}.`
    : `${position}.`;
}
