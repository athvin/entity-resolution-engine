/**
 * First-run state, per user per workspace (#1404, epic #1396).
 *
 * "First time" is asked of a (user, workspace) pair, not of a user: someone who
 * founded Acme and is later invited to Globex is a first-timer in Globex. So
 * the state lives on the server, one row per membership that was created after
 * this shipped, and a browser flag would forget the reader on every new device.
 *
 * Shared by the BFF (which stores it) and the shell (which offers the tour), so
 * it holds no credential and reads nothing.
 */

/** Which tour a membership is offered: the founder's "build it", or the
 * member's "find your way". */
export type TourKind = "founder" | "member";

export const TOUR_KINDS: readonly TourKind[] = ["founder", "member"];

/**
 * The current version of each kind's tour. A row offered an older version is
 * offered once more: bump this when a tour changes enough to be worth showing
 * again (#1406, #1407).
 */
export const TOUR_VERSIONS: Readonly<Record<TourKind, number>> = { founder: 1, member: 1 };

/** A row as the browser sees it. Timestamps are ISO strings, or null. */
export interface OnboardingState {
  kind: TourKind;
  version: number;
  offeredAt: string | null;
  startedAt: string | null;
  completedAt: string | null;
  dismissedAt: string | null;
  lastStep: string | null;
  /** Rust supplies this decision on the static workspace. Older replies omit it. */
  offer?: { show: boolean; resumeAt: string | null };
}

/**
 * Whether the offer card shows on landing in this workspace.
 *
 * - No row: a membership that predates this, or none at all. Never offered,
 *   so current users are not suddenly shown a tour.
 * - Finished or skipped: never again — unless the tour has since shipped a
 *   new version, which is offered once more.
 */
export function shouldOffer(
  state: OnboardingState | null,
  versions: Readonly<Record<TourKind, number>> = TOUR_VERSIONS,
): boolean {
  if (state === null) return false;
  if (state.offer) return state.offer.show;
  if (state.version < versions[state.kind]) return true;
  return state.completedAt === null && state.dismissedAt === null;
}

/**
 * Whether the offer is to resume rather than to start: a tour begun on this
 * version, left part-way, with a step to go back to.
 */
export function resumesAt(
  state: OnboardingState,
  versions: Readonly<Record<TourKind, number>> = TOUR_VERSIONS,
): string | null {
  if (state.offer) return state.offer.resumeAt;
  if (state.version < versions[state.kind]) return null;
  if (state.startedAt === null || state.completedAt !== null) return null;
  return state.lastStep;
}

/** The card's words (#1404). The workspace is named, because "first time" is
 * about this workspace in particular. A fresh offer is its title and two
 * buttons, nothing more; a resumed one says why it is back. */
export function offerCopy(
  kind: TourKind,
  workspace: string,
  resuming: boolean,
): { title: string; body: string | null; start: string } {
  if (resuming) {
    return {
      title: `Pick up the ${workspace} tour?`,
      body: "You stopped part-way. It carries on from the step you left.",
      start: "Resume tour",
    };
  }
  return {
    title:
      kind === "founder"
        ? `Welcome to ${workspace}. Take the 3-minute tour?`
        : `New to ${workspace}'s workspace? Take a 2-minute look around.`,
    body: null,
    start: "Start tour",
  };
}

/** What the browser may change. The server stamps every time itself. */
export interface OnboardingPatch {
  org: string;
  kind: TourKind;
  offered?: true;
  started?: true;
  completed?: true;
  dismissed?: true;
  lastStep?: string;
}

const STEP_ID = /^[a-z0-9]+(?:-[a-z0-9]+)*$/;

/**
 * Read a PATCH body, or `null` for anything malformed. A step id is a tour's
 * own kebab-case constant, so anything else is refused rather than stored.
 */
export function parsePatch(body: unknown): OnboardingPatch | null {
  if (typeof body !== "object" || body === null) return null;
  const raw = body as Record<string, unknown>;
  if (typeof raw.org !== "string" || raw.org.length === 0) return null;
  if (typeof raw.kind !== "string" || !(TOUR_KINDS as readonly string[]).includes(raw.kind)) {
    return null;
  }
  const patch: OnboardingPatch = { org: raw.org, kind: raw.kind as TourKind };
  for (const flag of ["offered", "started", "completed", "dismissed"] as const) {
    if (raw[flag] === undefined) continue;
    if (raw[flag] !== true) return null;
    patch[flag] = true;
  }
  if (raw.lastStep !== undefined) {
    if (
      typeof raw.lastStep !== "string" ||
      raw.lastStep.length > 64 ||
      !STEP_ID.test(raw.lastStep)
    ) {
      return null;
    }
    patch.lastStep = raw.lastStep;
  }
  return patch;
}
