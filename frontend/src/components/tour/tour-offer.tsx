"use client";

import "@/components/marketing/story.css";
import "./tour-offer.css";

import { useEffect, useId, useRef, useState } from "react";

import { Button } from "@/components/ui/button";
import { offerCopy, type TourKind } from "@/lib/domain/onboarding";
import { useMotionAllowed } from "@/lib/use-motion";

/**
 * The first-run offer (#1404): one card, on the first landing in a workspace
 * after founding or joining it, asking whether to take the tour.
 *
 * - **The marketing look, by the owner's exception.** It sits inside the
 *   `.marketing-site` token scope, as login, /welcome and /join do (#1403);
 *   the coachmarks the tour then shows stay in the app's own look.
 * - **One scene, with a poster.** Three records draw together into one golden
 *   record. The resting picture is the poster, which is what reduced motion
 *   sees; the movement plays once, only where motion is allowed, and the
 *   scene is decorative, so nothing in it is read.
 * - **Dismissing is a plain fade**, and instant from the keyboard (motion.md's
 *   frequency gate: a key press never waits on an animation).
 * - **It does not take focus.** It arrives with the page, not because the
 *   reader did something, so it waits in the tab order to be reached.
 *
 * Loaded lazily by the shell, so the marketing stylesheet reaches a page only
 * when a card is actually offered there.
 */
export interface TourOfferProps {
  kind: TourKind;
  workspace: string;
  resuming: boolean;
  /** Called once, when the card first renders. */
  onShown: () => void;
  onStart: () => void;
  onSkip: () => void;
}

export default function TourOffer({
  kind,
  workspace,
  resuming,
  onShown,
  onStart,
  onSkip,
}: TourOfferProps) {
  const titleId = useId();
  const copy = offerCopy(kind, workspace, resuming);
  const [leaving, setLeaving] = useState(false);
  const motionAllowed = useMotionAllowed();
  const shown = useRef(false);
  const onShownRef = useRef(onShown);
  onShownRef.current = onShown;

  useEffect(() => {
    if (shown.current) return;
    shown.current = true;
    onShownRef.current();
  }, []);

  // The fade's own end removes the card; the timer is the fallback for a
  // frame that never paints (a hidden tab), as the receipts' rows do.
  useEffect(() => {
    if (!leaving) return;
    const timer = setTimeout(onSkip, 400);
    return () => {
      clearTimeout(timer);
    };
  }, [leaving, onSkip]);

  return (
    <section
      aria-labelledby={titleId}
      data-testid="tour-offer"
      data-kind={kind}
      className={
        "marketing-site tour-offer bg-card text-card-foreground fixed inset-x-3 bottom-20 z-50 flex flex-col gap-3 rounded-xl border p-5 shadow-lg sm:inset-x-auto sm:right-6 sm:w-96 lg:bottom-6" +
        (leaving ? " animate-fade-out" : "")
      }
      onAnimationEnd={(event) => {
        if (leaving && event.target === event.currentTarget) onSkip();
      }}
    >
      <div className="tour-offer-scene" aria-hidden>
        <span className="tour-offer-mark" data-mark="1" />
        <span className="tour-offer-mark" data-mark="2" />
        <span className="tour-offer-mark" data-mark="3" />
        <span className="tour-offer-golden" />
      </div>
      <h2 id={titleId} className="text-lg leading-snug font-semibold text-balance">
        {copy.title}
      </h2>
      {copy.body && <p className="story-muted text-sm">{copy.body}</p>}
      <div className="flex flex-wrap items-center gap-2 pt-1">
        <Button onClick={onStart} data-testid="tour-offer-start">
          {copy.start}
        </Button>
        <Button
          variant="ghost"
          data-testid="tour-offer-skip"
          onClick={(event) => {
            // From the keyboard, or with motion off, there is nothing to wait for.
            if (event.detail === 0 || !motionAllowed) onSkip();
            else setLeaving(true);
          }}
        >
          Skip, I&apos;ll explore
        </Button>
      </div>
    </section>
  );
}
