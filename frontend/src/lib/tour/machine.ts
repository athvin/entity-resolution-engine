import type { OrgRole } from "@/lib/auth/types";
import type { StepPrepared, TourDefinition, TourInput, TourStep } from "./types";

/**
 * A tour in progress, as plain data: which steps apply, where the reader is,
 * and which steps they have already done. The provider holds one of these and
 * every transition is a function here, so the rules are unit-tested without a
 * DOM (#1405).
 */
export interface TourRun {
  tour: TourDefinition;
  /** The tour's steps less the ones this reader's role does not see. */
  steps: readonly TourStep[];
  index: number;
  /** Steps whose completion condition has been met. A done step stays done,
   * so going Back to it never locks its Next again. */
  done: ReadonlySet<string>;
  /** Which way the reader last moved, so a step skipped on arrival is passed
   * in that direction. */
  direction: 1 | -1;
  /** How the last step change was asked for; `start` for the first step. */
  input: TourInput | "start";
}

/** The steps a reader in `role` sees. A role-gated step is left out for a
 * reader with no role in the org. */
export function applicableSteps(tour: TourDefinition, role: OrgRole | null): readonly TourStep[] {
  return tour.steps.filter(
    (step) => step.roles === undefined || (role !== null && step.roles.includes(role)),
  );
}

/**
 * Start `tour`, at the step called `at` when it is given and still applies
 * (resuming at `last_step`, #1404), else at the first. `null` when no step
 * applies to this reader at all, so there is nothing to show.
 */
export function startRun(
  tour: TourDefinition,
  role: OrgRole | null,
  at?: string | null,
): TourRun | null {
  const steps = applicableSteps(tour, role);
  if (steps.length === 0) return null;
  const resumed = at ? steps.findIndex((step) => step.id === at) : -1;
  return {
    tour,
    steps,
    index: Math.max(resumed, 0),
    done: new Set(),
    direction: 1,
    input: "start",
  };
}

/** A step as its `prepare` decided it, or `null` to leave it out. */
export function applyPrepared(step: TourStep, prepared: StepPrepared): TourStep | null {
  if (prepared === null) return null;
  const { route, completion, ...rest } = prepared;
  const next: TourStep = { ...step };
  for (const [key, value] of Object.entries(rest)) {
    if (value !== undefined) Object.assign(next, { [key]: value });
  }
  if (route !== undefined) next.route = () => route;
  if (completion === null) delete next.completion;
  else if (completion !== undefined) next.completion = completion;
  return next;
}

/**
 * The run over its prepared steps (each through `applyPrepared`, the left-out
 * ones removed), at the step called `at` when it is still there. `null` when
 * nothing is left to show.
 */
export function withSteps(
  run: TourRun,
  steps: readonly TourStep[],
  at?: string | null,
): TourRun | null {
  if (steps.length === 0) return null;
  const resumed = at ? steps.findIndex((step) => step.id === at) : -1;
  return { ...run, steps, index: Math.max(resumed, 0) };
}

/** The step on screen. */
export function currentStep(run: TourRun): TourStep {
  const step = run.steps[run.index];
  // `startRun` never builds an empty run and every move clamps, so this
  // cannot be reached; the throw keeps the type honest.
  if (!step) throw new Error(`tour ${run.tour.id} has no step ${String(run.index)}`);
  return step;
}

/** Whether the step on screen is waiting for its completion condition. */
export function isWaiting(run: TourRun): boolean {
  const step = currentStep(run);
  return step.completion !== undefined && !run.done.has(step.id);
}

export function isLast(run: TourRun): boolean {
  return run.index === run.steps.length - 1;
}

/** Mark `stepId` done. Returns the same run when nothing changed, so a
 * condition that keeps reporting true causes no re-render. */
export function markDone(run: TourRun, stepId: string): TourRun {
  if (run.done.has(stepId)) return run;
  return { ...run, done: new Set([...run.done, stepId]) };
}

/** The result of a move: the run carries on, or it has just finished. */
export type Moved = { kind: "run"; run: TourRun } | { kind: "finished"; run: TourRun };

/**
 * Next. Refused (the same run back) while the step waits on its condition,
 * unless `force` — the Skip a step offers when its anchor is not on screen,
 * since a condition on something nobody can reach would hang the tour.
 * Past the last step the run is finished.
 */
export function next(run: TourRun, input: TourInput, force = false): Moved {
  if (isWaiting(run) && !force) return { kind: "run", run };
  if (isLast(run)) return { kind: "finished", run };
  return { kind: "run", run: { ...run, index: run.index + 1, direction: 1, input } };
}

/** Back, which never waits. The first step stays where it is. */
export function back(run: TourRun, input: TourInput): TourRun {
  if (run.index === 0) return run;
  return { ...run, index: run.index - 1, direction: -1, input };
}

/**
 * Pass over the step on screen because its `skipIf` held, in the direction
 * the reader was moving. Skipping forward off the end finishes the run;
 * skipping back off the start turns round, so the reader lands on the first
 * step that applies rather than nowhere.
 */
export function skipCurrent(run: TourRun): Moved {
  if (run.direction === 1) {
    if (isLast(run)) return { kind: "finished", run };
    return { kind: "run", run: { ...run, index: run.index + 1 } };
  }
  if (run.index === 0) {
    if (isLast(run)) return { kind: "finished", run };
    return { kind: "run", run: { ...run, index: 1, direction: 1 } };
  }
  return { kind: "run", run: { ...run, index: run.index - 1 } };
}

/** "Step 3 of 7". A closing card is not a step: it is not counted, and on
 * one `n` is past `of`, which the coachmark takes as "say no position". */
export function stepPosition(run: TourRun): { n: number; of: number } {
  const counted = run.steps.filter((step) => !step.closing);
  const before = run.steps.slice(0, run.index).filter((step) => !step.closing).length;
  return { n: before + 1, of: counted.length };
}

/**
 * Jump forward to the step called `to` (a step's "Skip ahead"). Unknown or
 * not ahead of the reader: the same run back, so a jump can never go
 * backwards or nowhere.
 */
export function jumpTo(run: TourRun, to: string, input: TourInput): TourRun {
  const index = run.steps.findIndex((step) => step.id === to);
  if (index <= run.index) return run;
  return { ...run, index, direction: 1, input };
}

/** What the forward button says. A step that waited says it is done. */
export function nextLabel(run: TourRun): string {
  const step = currentStep(run);
  const waited = step.completion !== undefined && run.done.has(step.id);
  if (isLast(run)) return waited ? "Done — finish" : "Finish";
  return waited ? "Done — next" : "Next";
}

/** What the polite live region says when a step comes up. */
export function announcement(run: TourRun): string {
  const step = currentStep(run);
  if (step.closing) return step.title;
  const { n, of } = stepPosition(run);
  return `Step ${String(n)} of ${String(of)}: ${step.title}`;
}

/** The `data-tour` ids a click completion listens for: the condition's own,
 * else the step's anchor. Empty for a step that does not wait on a click. */
export function clickTargets(step: TourStep): readonly string[] {
  if (step.completion?.kind !== "click") return [];
  const named = step.completion.anchor ?? step.anchor;
  if (named === undefined) return [];
  return typeof named === "string" ? [named] : named;
}

/**
 * Whether `pathname` is `target` or a page under it; with `below`, only a page
 * under it. The target's query and fragment are not part of the comparison,
 * since a pathname never carries them.
 */
export function routeReached(pathname: string, target: string, below = false): boolean {
  const path = target.split(/[?#]/, 1)[0] ?? target;
  const base = path.endsWith("/") ? path.slice(0, -1) : path;
  if (pathname.startsWith(`${base}/`) && pathname.length > base.length + 1) return true;
  return !below && pathname === base;
}
