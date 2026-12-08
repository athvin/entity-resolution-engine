/**
 * /welcome's five beats (#1403), as a pure reducer: the founder path is a
 * state machine, and the screen only draws its state.
 *
 * The rule it exists to hold is the motion rule's honesty clause — nothing is
 * shown before it is true. A beat moves on only because the person did
 * something (Continue, a name, a choice) or because the status endpoint
 * reported a phase. A phase is never inferred from time, never rewound by a
 * late or out-of-order poll, and a phase that arrives early simply lands:
 * there is no queue of animations to wait behind (`landedPhases`).
 *
 * Client-safe on purpose: the phases are restated here from
 * `src/lib/auth/signup-status.ts` (server-only), and a unit test holds the two
 * lists equal.
 */

export const BEATS = ["identity", "name", "kind", "provisioning", "ready"] as const;
export type Beat = (typeof BEATS)[number];

export const PHASES = [
  "registered",
  "provisioning",
  "config_ready",
  "dataset_ready",
  "keys_ready",
  "active",
] as const;
export type Phase = (typeof PHASES)[number];

export type EntityKind = "person" | "account";

/** The display name's bounds, as `POST /api/auth/signup/workspace` checks them. */
export const NAME_MIN = 2;
export const NAME_MAX = 60;

export interface WelcomeState {
  readonly beat: Beat;
  readonly name: string;
  readonly kind: EntityKind;
  readonly terms: boolean;
  /** "Email me product updates and tips" (#1847): off until ticked, and
   * nothing to do with the terms. */
  readonly updates: boolean;
  /** Set once the server accepted the workspace. */
  readonly org: string | null;
  /** The furthest phase the status endpoint has reported; null before any. */
  readonly phase: Phase | null;
  readonly failed: boolean;
}

export type WelcomeEvent =
  | { readonly type: "continue" }
  | { readonly type: "name"; readonly name: string }
  | { readonly type: "submit-name" }
  | { readonly type: "back" }
  | { readonly type: "kind"; readonly kind: EntityKind }
  | { readonly type: "terms"; readonly accepted: boolean }
  | { readonly type: "updates"; readonly accepted: boolean }
  | { readonly type: "created"; readonly org: string; readonly failed: boolean }
  | {
      readonly type: "status";
      readonly org: string;
      readonly phase: Phase;
      readonly failed: boolean;
    }
  | { readonly type: "retry"; readonly org: string; readonly failed: boolean };

export const WELCOME_START: WelcomeState = {
  beat: "identity",
  name: "",
  kind: "person",
  terms: false,
  updates: false,
  org: null,
  phase: null,
  failed: false,
};

export function nameIsValid(name: string): boolean {
  const trimmed = name.trim();
  return trimmed.length >= NAME_MIN && trimmed.length <= NAME_MAX;
}

export function phaseIndex(phase: Phase | null): number {
  return phase === null ? -1 : PHASES.indexOf(phase);
}

/** Every phase reached so far, in order — what the provisioning scene draws as landed. */
export function landedPhases(state: Pick<WelcomeState, "phase">): readonly Phase[] {
  return PHASES.slice(0, phaseIndex(state.phase) + 1);
}

export function reduceWelcome(state: WelcomeState, event: WelcomeEvent): WelcomeState {
  switch (event.type) {
    case "continue":
      return state.beat === "identity" ? { ...state, beat: "name" } : state;
    case "name":
      return state.beat === "name" ? { ...state, name: event.name } : state;
    case "submit-name":
      return state.beat === "name" && nameIsValid(state.name) ? { ...state, beat: "kind" } : state;
    case "back":
      if (state.beat === "name") return { ...state, beat: "identity" };
      if (state.beat === "kind") return { ...state, beat: "name" };
      return state;
    case "kind":
      return state.beat === "kind" ? { ...state, kind: event.kind } : state;
    case "terms":
      return state.beat === "kind" ? { ...state, terms: event.accepted } : state;
    case "updates":
      return state.beat === "kind" ? { ...state, updates: event.accepted } : state;
    case "created":
      // The server holds the workspace from here: the first phase is shown
      // only when the status endpoint reports it, not because it was created.
      if (state.beat !== "kind") return state;
      return { ...state, beat: "provisioning", org: event.org, phase: null, failed: event.failed };
    case "status": {
      if (state.org !== event.org || state.beat === "ready") return state;
      // A late or out-of-order poll never takes back a phase already shown.
      const phase = phaseIndex(event.phase) > phaseIndex(state.phase) ? event.phase : state.phase;
      if (event.failed) return { ...state, phase, failed: true };
      if (phase === "active") return { ...state, beat: "ready", phase, failed: false };
      return { ...state, phase, failed: false };
    }
    case "retry":
      // "Try again" re-runs provisioning for the same workspace, from the top.
      if (state.org !== event.org || state.beat !== "provisioning") return state;
      return { ...state, phase: null, failed: event.failed };
  }
}
