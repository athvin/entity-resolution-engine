"use client";

import { useState, useSyncExternalStore } from "react";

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
