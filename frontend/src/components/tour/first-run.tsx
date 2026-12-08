"use client";

import { useQueryClient } from "@tanstack/react-query";
import { lazy, Suspense, useCallback, useState } from "react";

import { resumesAt, shouldOffer, type OnboardingPatch } from "@/lib/domain/onboarding";
import { sendOnboarding, useOnboarding, type OnboardingRead } from "@/lib/query/onboarding";
import { queryKeys } from "@/lib/query/keys";
import { tourForKind } from "@/lib/tour/registry";
import { useTour } from "./tour-provider";

/**
 * First-run, in the shell (#1404): the offer on landing, the replay entry
 * points, and the writes that keep the stored state current.
 *
 * Everything here is inert without the tour engine: `useTour()` is `null`
 * when `ERWEB_TOURS_ENABLED` is off, so no state is read and nothing renders.
 * An impersonating session is the other blanket "no": viewing as a tenant is
 * never anyone's first time.
 */

/** The marketing-look card, fetched only when one is actually offered. */
const TourOffer = lazy(() => import("./tour-offer"));

/**
 * Record a change and keep the cached read in step with what the server now
 * holds, so a later landing in this tab reads the same as a fresh one would.
 */
export function useReportOnboarding(org: string): (patch: Omit<OnboardingPatch, "org">) => void {
  const client = useQueryClient();
  return useCallback(
    (patch) => {
      void sendOnboarding({ ...patch, org }).then((after) => {
        if (!after) return;
        client.setQueryData<OnboardingRead>(queryKeys.onboarding(org), (read) =>
          read ? { ...read, onboarding: after } : read,
        );
      });
    },
    [client, org],
  );
}

/** The offer card, when this landing is the reader's first time here. */
export function FirstRunOffer({ org, impersonating }: { org: string; impersonating: boolean }) {
  const tour = useTour();
  const read = useOnboarding(org, tour !== null && !impersonating);
  const report = useReportOnboarding(org);
  // Once answered, the card is gone for the rest of this landing, whatever
  // the stored state then says: leaving a tour part-way is not a reason to be
  // asked again at once. The next landing reads it afresh.
  const [answered, setAnswered] = useState(false);

  const state = read.data?.onboarding ?? null;
  if (!tour || impersonating || answered || tour.active || !shouldOffer(state) || !state) {
    return null;
  }
  const tourId = tourForKind(state.kind, tour.tours);
  if (!tourId) return null;
  const at = resumesAt(state);
  const { kind } = state;

  return (
    <Suspense fallback={null}>
      <TourOffer
        kind={kind}
        workspace={read.data?.workspace ?? org}
        resuming={at !== null}
        onShown={() => {
          report({ kind, offered: true });
        }}
        onStart={() => {
          setAnswered(true);
          tour.start(tourId, { at });
        }}
        onSkip={() => {
          setAnswered(true);
          report({ kind, dismissed: true });
        }}
      />
    </Suspense>
  );
}

/** A menu or the ⌘K palette, open: what asked for the tour, still closing. */
const ASKING = '[role="menu"], [cmdk-dialog]';

/**
 * Run `start` once the menu or palette it was chosen from has gone. Both hand
 * focus back to whatever opened them as they close, from a timer Radix sets
 * when they unmount, and that would take focus straight back off the
 * coachmark the tour just put it in. So wait for a frame in which neither is
 * in the page, then one more task, which lands after that hand-back. Bounded,
 * so a menu that never leaves cannot hold the tour forever.
 */
function afterAskingCloses(start: () => void): void {
  let frames = 0;
  const tick = () => {
    frames += 1;
    if (document.querySelector(ASKING) !== null && frames < 60) {
      requestAnimationFrame(tick);
      return;
    }
    window.setTimeout(start, 0);
  };
  requestAnimationFrame(tick);
}

/**
 * "Start tour", for ⌘K and the Help menu: the tour for this workspace's kind
 * of first run, from step 1. `null` where there is nothing to start: tours
 * off, an impersonating session, or no tour registered for the kind yet. A
 * reader with no stored state (a membership from before #1404) gets the
 * member tour, and its progress is simply not recorded.
 */
export function useTourReplay(org: string, impersonating: boolean): (() => void) | null {
  const tour = useTour();
  const read = useOnboarding(org, tour !== null && !impersonating);
  if (!tour || impersonating) return null;
  const tourId = tourForKind(read.data?.onboarding?.kind ?? "member", tour.tours);
  if (!tourId) return null;
  return () => {
    afterAskingCloses(() => {
      tour.start(tourId, { at: null });
    });
  };
}
