"use client";

import { useCallback, useEffect, useState, useSyncExternalStore } from "react";

/**
 * The app's rule for state-change motion, in code.
 *
 * > The first render of every surface is a still picture of its current
 * > state. Motion plays only when a value changes while the user is watching,
 * > because a later read or poll shows it. Nothing moves when data first
 * > arrives, and nothing moves at click time for a lake change.
 *
 * (`frontend-design-system/references/motion.md`, "Seen while watching".)
 *
 * Two consequences make the rule worth having in code rather than in review:
 *
 *   - **Honesty.** A lake mutation is a job. Motion tied to the click would
 *     show an entity merged or split before the lake says so; motion tied to a
 *     later read can only show what the server has already reported.
 *   - **Stable gates.** A screenshot baseline and the axe sweep only ever load
 *     a page and look at it. Under this rule a freshly loaded page never
 *     animates, so neither can sample a frame mid-motion.
 *
 * The stagger arithmetic lives in `./motion`; this module holds the stateful
 * half, which needs the client.
 */

const REDUCED_MOTION = "(prefers-reduced-motion: reduce)";

function subscribeVisibility(onChange: () => void): () => void {
  document.addEventListener("visibilitychange", onChange);
  return () => {
    document.removeEventListener("visibilitychange", onChange);
  };
}

function pageVisible(): boolean {
  return document.visibilityState === "visible";
}

function subscribeReducedMotion(onChange: () => void): () => void {
  const query = window.matchMedia(REDUCED_MOTION);
  query.addEventListener("change", onChange);
  return () => {
    query.removeEventListener("change", onChange);
  };
}

function reducedMotion(): boolean {
  return window.matchMedia(REDUCED_MOTION).matches;
}

/**
 * Whether the page is visible. The server answers `false`: nobody is watching
 * a server render, so nothing rendered there may count as seen.
 */
export function usePageVisible(): boolean {
  return useSyncExternalStore(subscribeVisibility, pageVisible, () => false);
}

/**
 * Whether script-driven motion may play: the reader has not asked for less
 * motion and the tab is visible.
 *
 * CSS animations do not need this. The reduced-motion clamp in `globals.css`
 * already takes every `animate-*` class to its end state, so a CSS entrance
 * keyed off {@link useObservedChange} is correct under the preference with no
 * extra work. This is for what that clamp cannot reach: a Web Animations call,
 * a `motion/react` animation, or a `document.startViewTransition` started by
 * hand. The server answers "not allowed".
 */
export function useMotionAllowed(): boolean {
  const visible = usePageVisible();
  const reduced = useSyncExternalStore(subscribeReducedMotion, reducedMotion, () => true);
  return visible && !reduced;
}

/**
 * How many times `value` has changed while the page was visible, counted from
 * this component's mount.
 *
 * It is `0` on the first render and after every remount, which is what keeps a
 * freshly loaded page still. A change that lands while the tab is hidden is
 * absorbed without counting: the reader was not watching, so when they come
 * back the new state is simply there.
 *
 * `undefined` means "not known yet", which is what a query's data is before it
 * lands, so the first defined value is still the first value: data arriving is
 * not a change. A consumer can therefore observe `query.data?.state` from the
 * first render without the load itself reading as the run moving.
 *
 * Use the count as the `key` of the element that moves, and add the animation
 * class only when it is non-zero. A new key remounts the element, which
 * restarts its CSS animation; zero means no class, so the first render carries
 * none:
 *
 * ```tsx
 * const seen = useObservedChange(task.state);
 * <span key={seen} className={seen > 0 ? "animate-mark-in" : undefined} />
 * ```
 *
 * `equals` defaults to `Object.is`, which is right for the strings and numbers
 * this is meant for. Pass one for anything structural, or the hook will count
 * every new object a refetch returns as a change.
 */
export function useObservedChange<T>(
  value: T,
  equals: (previous: T, next: T) => boolean = Object.is,
): number {
  const visible = usePageVisible();
  const [observed, setObserved] = useState({ value, seen: 0 });
  if (!equals(observed.value, value)) {
    // React's pattern for adjusting state to a changed input during render:
    // the update is applied before anything commits, so no frame ever shows
    // the stale count.
    const counts = visible && observed.value !== undefined;
    const next = { value, seen: counts ? observed.seen + 1 : observed.seen };
    setObserved(next);
    return next.seen;
  }
  return observed.seen;
}

/**
 * The longest a departing row is kept if its exit never reports ending: it was
 * never painted, say, in a tab that lost focus mid-exit. Normally the row goes
 * when its own `animationend` fires (`settle`), which is what keeps a slow
 * frame from removing a row before its exit has even started. Generous on
 * purpose: CI's Linux WebKit was measured holding the frame for ~940ms between
 * the exit class landing and the animation starting.
 */
export const LEAVE_MS = 2000;

/**
 * A list whose departed rows leave before they disappear: the removal queue
 * an exit needs, because an exit has to outlive the state that held its row.
 *
 * `rows` holds the current rows, plus each row that the previous list held and
 * this one does not, back in its old place and marked `leaving`. The caller
 * gives a leaving row its exit class (`animate-row-leave`) and calls `settle`
 * with its key from `onAnimationEnd`; after `ms` a row goes regardless.
 *
 * The same rule as {@link useObservedChange} decides what counts:
 * - `undefined` is "not loaded yet", so the first list is where it starts,
 *   not a change;
 * - a departure is kept for its exit only while the page is visible and the
 *   reader has not asked for less motion; otherwise the row is simply gone.
 *
 * Pass `rows` with a stable identity while it is unchanged, as a query's data
 * has.
 */
export function useLeaving<T>(
  rows: readonly T[] | undefined,
  keyOf: (row: T) => string,
  ms: number = LEAVE_MS,
): { rows: { row: T; leaving: boolean }[]; settle: (key: string) => void } {
  const allowed = useMotionAllowed();
  const [previous, setPrevious] = useState(rows);
  const [leaving, setLeaving] = useState<{ key: string; row: T; index: number }[]>([]);
  let queue = leaving;
  if (previous !== rows && rows !== undefined) {
    const now = new Set(rows.map(keyOf));
    const gone =
      allowed && previous !== undefined
        ? previous
            .map((row, index) => ({ key: keyOf(row), row, index }))
            .filter((entry) => !now.has(entry.key))
        : [];
    // A row that came back is no longer leaving.
    queue = [...leaving.filter((entry) => !now.has(entry.key)), ...gone];
    setPrevious(rows);
    setLeaving(queue);
  }
  useEffect(() => {
    if (leaving.length === 0) return;
    const timer = setTimeout(() => {
      setLeaving([]);
    }, ms);
    return () => {
      clearTimeout(timer);
    };
  }, [leaving, ms]);
  const settle = useCallback((key: string) => {
    setLeaving((current) => current.filter((entry) => entry.key !== key));
  }, []);
  const merged: { row: T; leaving: boolean }[] = (rows ?? []).map((row) => ({
    row,
    leaving: false,
  }));
  for (const entry of [...queue].sort((a, b) => a.index - b.index)) {
    merged.splice(Math.min(entry.index, merged.length), 0, { row: entry.row, leaving: true });
  }
  return { rows: merged, settle };
}

/**
 * The keys that arrived while the page was being watched. `undefined` is "not
 * loaded yet", so the first list is where it starts: nothing has arrived on
 * the first render, after a remount, or when the data lands. A key that lands
 * in a hidden tab is absorbed. A caller gives an arrived row its entrance
 * class; the row mounts with it, so the entrance plays once.
 */
export function useArrivals(keys: readonly string[] | undefined): ReadonlySet<string> {
  const visible = usePageVisible();
  const [state, setState] = useState<{ known: Set<string> | null; arrived: Set<string> }>(() => ({
    known: keys === undefined ? null : new Set(keys),
    arrived: new Set<string>(),
  }));
  if (keys === undefined) return state.arrived;
  if (state.known === null) {
    setState({ known: new Set(keys), arrived: state.arrived });
    return state.arrived;
  }
  const known = state.known;
  const fresh = keys.filter((key) => !known.has(key));
  if (fresh.length > 0) {
    const next = {
      known: new Set([...known, ...fresh]),
      arrived: visible ? new Set([...state.arrived, ...fresh]) : state.arrived,
    };
    setState(next);
    return next.arrived;
  }
  return state.arrived;
}
