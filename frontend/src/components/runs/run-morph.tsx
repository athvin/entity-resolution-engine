"use client";

import { ViewTransition, useEffect, useSyncExternalStore, type ReactNode } from "react";

/**
 * The run a "watch" link is opening, from the moment its navigation starts
 * until the run page has mounted (#1351, #1645).
 *
 * Why state and not a transition type. The morph used to ride on a `run-open`
 * transition type, but React queues transition types on the ROOT and the
 * first transition-lane commit claims them all. A navigation whose page is not
 * cached yet suspends; when its render is pinged and suspends again, the
 * `useDeferredValue` in Next's layout router spawns a deferred lane that can
 * commit on its own first: a commit that changes nothing, and takes
 * `run-open` with it. The navigation then commits with no type, the pair
 * resolves to `none`, and no transition starts. On a phone the strip is
 * prefetched only once it scrolls into view, so a tap soon after scrolling
 * lost the morph about one time in fifteen. A mark the click sets cannot be
 * claimed by a commit that has nothing to do with it.
 */
let opening: string | null = null;
const listeners = new Set<() => void>();

function setOpening(jobId: string | null) {
  if (opening === jobId) return;
  opening = jobId;
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/**
 * Mark the run a navigation is opening. Call it as the navigation starts: a
 * Link's `onNavigate` ({@link runOpenLink}), or just before `router.push`. The
 * mark is an urgent update, so the source re-renders as the morph's source
 * before the navigation's own commit.
 */
export function openRun(jobId: string): void {
  setOpening(jobId);
}

/** The props that make a Link a "watch" link: it opens its run into the run page's header. */
export function runOpenLink(jobId: string): { onNavigate: () => void } {
  return {
    onNavigate: () => {
      openRun(jobId);
    },
  };
}

/** The name a run's source and its page's header share. */
export function runMorphName(jobId: string): string {
  return `run-${jobId.replace(/[^a-zA-Z0-9-]+/g, "-")}`;
}

/**
 * One end of the run morph: the card or strip a reader clicks "watch" on, and
 * the run page's header it opens into (`page`). Both ends carry the same name,
 * and while their run is being opened both share `run-morph`, so the
 * navigation pairs them and the box travels from one to the other
 * (globals.css, `.run-morph`).
 *
 * Every other way in leaves both ends at `none`: the back button, the
 * sidebar, a jobs-table row and ⌘K never mark the run, and the page clears the
 * mark once it has mounted. `default="none"` keeps it still for everything
 * else: the rail updating, the strip arriving, a state chip changing. One name
 * per page, as a duplicate aborts the whole transition: the runs table's rows
 * are never wrapped.
 */
export function RunMorph({
  jobId,
  page = false,
  children,
}: {
  jobId: string;
  /** The run page's header: the end the run opens into. */
  page?: boolean;
  children: ReactNode;
}) {
  const morph = useSyncExternalStore(
    subscribe,
    () => opening === jobId,
    () => false,
  );
  useEffect(() => {
    // The run is open: what comes next (Back, the sidebar) must not morph.
    if (page && morph) setOpening(null);
  }, [page, morph]);
  useEffect(
    () => () => {
      // A source left for somewhere else before its run opened.
      if (!page && opening === jobId) setOpening(null);
    },
    [page, jobId],
  );
  return (
    <ViewTransition name={runMorphName(jobId)} share={morph ? "run-morph" : "none"} default="none">
      {children}
    </ViewTransition>
  );
}
