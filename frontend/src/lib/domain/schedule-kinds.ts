/**
 * What the Schedules screen can put on a cron, and what each one needs.
 *
 * The server schedules eight kinds (`SCHEDULABLE_KINDS` in
 * `rust/crates/er-server/src/lib.rs`); this screen offers six. `train` and
 * `apply_approved` are left out on purpose — #1610 scoped the screen to
 * scheduled Salesforce pulls and profiles on top of the four it already had.
 *
 * Every label is `jobKindLabel`'s, so a schedule and the job it starts are
 * called the same thing on this screen and on the runs list.
 */
import { jobKindLabel } from "./run-kinds";

export interface ScheduleKind {
  readonly kind: string;
  readonly label: string;
  /** One line under the picker for the kinds whose effect is not obvious. */
  readonly hint: string | null;
}

function kind(name: string, hint: string | null = null): ScheduleKind {
  return { kind: name, label: jobKindLabel(name), hint };
}

export const SCHEDULE_KINDS: readonly ScheduleKind[] = [
  kind("run_all_incremental"),
  kind("run_all_full"),
  kind("correct"),
  kind(
    "extract",
    "Pulls one Salesforce object into a source of this dataset. Each pull after the first fetches only the records changed since the last one.",
  ),
  kind(
    "profile",
    "Profiles this dataset's standardized records. A series of profiles shows the data drifting over time.",
  ),
  kind("lake_maintain"),
];

/** The Salesforce pull's fields, as the form holds them. */
export interface PullFields {
  connection_id: string;
  object: string;
  source: string;
  mode: string;
}

export type ScheduleParams =
  { ok: true; params?: Record<string, string> } | { ok: false; error: string };

/**
 * The params a schedule is created with, or what is missing.
 *
 * A pull's params are its whole meaning: the server validates them with the
 * same parser the executor uses (`extract_params.rs`) and refuses a schedule
 * without them, because a bare `{}` would enqueue a job that fails at planning
 * on every tick. This checks the same three required fields first so the form
 * can say which one is missing in words rather than relaying a `param:` error.
 *
 * Every other kind sends no params: the server's defaults are the useful
 * schedule — a profile with none is the standardized corpus at tier 1 with
 * exact counts (`profile_params.rs`).
 */
export function scheduleParams(name: string, fields: PullFields): ScheduleParams {
  if (name !== "extract") return { ok: true };
  const connection_id = fields.connection_id.trim();
  const object = fields.object.trim();
  const source = fields.source.trim();
  if (connection_id === "") return { ok: false, error: "choose a Salesforce connection" };
  if (object === "") return { ok: false, error: "name the Salesforce object to pull" };
  if (source === "") return { ok: false, error: "choose the source the records land in" };
  if (fields.mode !== "incremental" && fields.mode !== "full") {
    return { ok: false, error: "a pull is either incremental or full" };
  }
  return { ok: true, params: { connection_id, object, source, mode: fields.mode } };
}
