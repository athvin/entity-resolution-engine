import type { OrgRole } from "@/lib/auth/types";

/**
 * The tour engine's vocabulary (#1405, epic #1396).
 *
 * A tour is a list of steps. Each step points at one real control on a real
 * screen, says what it is, and may wait for the reader to actually use it
 * before Next unlocks. The engine is shared: the founder tour (#1406) and the
 * member tour (#1407) are data in this shape and nothing else.
 *
 * Everything a step carries that depends on where the reader is takes a
 * {@link TourContext}, so a step never reads the URL or the session itself.
 */

/** Where the reader is, handed to every function a step carries. */
export interface TourContext {
  org: string;
  /** The dataset segment of the URL, or `default` off a dataset screen. */
  ds: string;
  /** The reader's role in this org. `null` for a super admin reaching it
   * without a membership: a role-gated step is then left out. */
  role: OrgRole | null;
  /** The page the reader is on. A step whose route depends on it (a flow that
   * is already carrying the reader to the step's place) reads it here. */
  pathname: string;
}

/**
 * What "done" means for a step whose Next waits.
 *
 * - `click`: the anchor (or the named one, or any of several) was clicked.
 * - `route`: the reader reached this path, or a page under it; with `below`,
 *   only a page under it (a record's page, not the list it was opened from).
 * - `server`: some server state became true, for example "a job for this
 *   dataset is running". Polled every `intervalMs`, and re-checked at once
 *   whenever `subscribe` calls back, for a step that has an event to wait on.
 */
export type TourCompletion =
  | { kind: "click"; anchor?: string | readonly string[] | undefined }
  | { kind: "route"; path: (context: TourContext) => string; below?: boolean | undefined }
  | {
      kind: "server";
      check: (context: TourContext, signal: AbortSignal) => Promise<boolean>;
      intervalMs?: number | undefined;
      subscribe?: ((context: TourContext, recheck: () => void) => () => void) | undefined;
    };

export interface TourStep {
  /** Stable across releases: it is what `last_step` stores (#1404). */
  id: string;
  title: string;
  /** One or two sentences. */
  body: string;
  /** The `data-tour` id of the element this step points at. Without one the
   * coachmark is centred, which is what an introduction or a closing step
   * wants. The engine never finds an element by its class or its text. */
  anchor?: string | undefined;
  /** Navigate here on entering the step, then wait for the anchor. `null`
   * stays where the reader is: a step that the previous step's own link
   * brings them to, whose address is not known until they arrive. */
  route?: ((context: TourContext) => string | null) | undefined;
  completion?: TourCompletion | undefined;
  /** Move on by itself the moment the completion holds. For a step whose
   * completing click takes the reader somewhere else, where this step's
   * anchor no longer is and the next step's already is. */
  advance?: "auto" | undefined;
  /** A way past a step that waits on something slow or failed: shown while
   * the step waits, it jumps to the step called `to`. */
  skipAhead?: { to: string; label: string } | undefined;
  /** The card after the last step: centred, not counted in "Step n of m". */
  closing?: boolean | undefined;
  /** Said under the body while Next waits for {@link completion}. */
  waiting?: string | undefined;
  /** Only these roles see the step (#1407's role-aware member tour). */
  roles?: readonly OrgRole[] | undefined;
  /** Leave the step out when this holds on arrival, for example on a screen
   * that has nothing to show yet (#1407). Checked each time it is reached. */
  skipIf?: ((context: TourContext) => boolean | Promise<boolean>) | undefined;
  /**
   * A look at the real workspace before the tour starts (#1407): pick the
   * step's example and point the step at it, word its copy with real names,
   * drop its wait, or leave the step out (`null`) when its screen would be
   * empty. Every step is prepared when the tour starts, so "Step n of m"
   * counts only the steps this reader will see. Read-only by contract: a
   * prepare only ever makes GET requests.
   */
  prepare?: ((context: TourContext, signal: AbortSignal) => Promise<StepPrepared>) | undefined;
}

/** What a step's `prepare` decided: `null` leaves it out; otherwise the parts
 * it changes. A `route` here is fixed; `completion: null` drops the wait. */
export type StepPrepared = null | {
  title?: string | undefined;
  body?: string | undefined;
  route?: string | null | undefined;
  anchor?: string | undefined;
  completion?: TourCompletion | null | undefined;
  waiting?: string | undefined;
};

export interface TourDefinition {
  id: string;
  /** Bumped when the tour changes enough to be offered again (#1404). */
  version: number;
  title: string;
  steps: readonly TourStep[];
}

/**
 * One change to a run's progress, for the store #1404 keeps per user and
 * workspace. `started` is the first step of a run being shown, `moved` any
 * later step, `completed` the last step's Finish, and `exited` the reader
 * leaving part-way, which keeps `lastStep` so the tour can resume there.
 */
export interface TourProgress {
  tourId: string;
  version: number;
  event: "started" | "moved" | "completed" | "exited";
  lastStep: string;
}

/** How a step change was asked for, which decides whether anything moves:
 * a keyboard step is instant (motion.md's frequency gate). */
export type TourInput = "pointer" | "keyboard";
