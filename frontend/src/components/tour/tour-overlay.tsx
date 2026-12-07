"use client";

import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";

import { Button } from "@/components/ui/button";
import { isRendered } from "@/lib/tour/anchors";
import { currentStep, isWaiting, nextLabel, stepPosition, type TourRun } from "@/lib/tour/machine";
import {
  boxMoved,
  coachLayout,
  spotlightBox,
  spotlightKeyframes,
  type Box,
  type CoachLayout,
  type Size,
} from "@/lib/tour/placement";
import type { TourInput } from "@/lib/tour/types";
import { useMotionAllowed } from "@/lib/use-motion";
import { cn } from "@/lib/utils";
import type { AnchorState } from "./tour-provider";

/**
 * What a tour step looks like (#1405): a spotlight on the real control and a
 * coachmark beside it, or a sheet across a phone's edge.
 *
 * - **The page stays usable.** Neither the spotlight nor its dimming takes a
 *   pointer event, so the very control the step points at can be clicked,
 *   and so can everything else.
 * - **The coachmark is a non-modal dialog.** Focus moves into it on each
 *   step and goes back where it came from on exit; Esc exits, and ← and →
 *   are Back and Next.
 * - **Only the spotlight moves**, by `transform` alone, between two anchors
 *   when a pointer asked for the step. A keyboard step, reduced motion and a
 *   hidden tab all land it instantly (motion.md's frequency gate).
 * - **App colours only.** It is built from the app's own tokens and
 *   primitives; the marketing look stops at the tour's intro card (#1403).
 */

/** The spotlight's move, a little faster than `--duration-base`: it follows
 * a press the reader just made. */
const SPOTLIGHT_MS = 200;
const EASE_EMPHASIZED = "cubic-bezier(0.2, 0, 0, 1)";

interface Geometry {
  viewport: Size;
  anchor: Box | null;
  card: Size;
}

function viewportSize(): Size {
  return {
    width: document.documentElement.clientWidth || window.innerWidth,
    height: window.innerHeight,
  };
}

function boxOf(element: Element): Box {
  const rect = element.getBoundingClientRect();
  return { top: rect.top, left: rect.left, width: rect.width, height: rect.height };
}

function sameGeometry(a: Geometry, b: Geometry): boolean {
  return (
    a.viewport.width === b.viewport.width &&
    a.viewport.height === b.viewport.height &&
    a.card.width === b.card.width &&
    a.card.height === b.card.height &&
    !boxMoved(a.anchor, b.anchor)
  );
}

/** A button press reports `detail` 0 when the keyboard made it. */
const inputOf = (event: React.MouseEvent): TourInput =>
  event.detail === 0 ? "keyboard" : "pointer";

export interface TourOverlayProps {
  run: TourRun;
  anchor: AnchorState;
  onNext: (input: TourInput, force?: boolean) => void;
  onBack: (input: TourInput) => void;
  onExit: () => void;
  /** The anchor left the page or stopped rendering; look for it again. */
  onAnchorLost: () => void;
  /** A step's "Skip ahead": jump to the step it names. */
  onJump?: ((to: string, input: TourInput) => void) | undefined;
}

export function TourOverlay({
  run,
  anchor,
  onNext,
  onBack,
  onExit,
  onAnchorLost,
  onJump,
}: TourOverlayProps) {
  const ids = useId();
  const titleId = `${ids}-title`;
  const bodyId = `${ids}-body`;
  const waitId = `${ids}-wait`;
  const cardRef = useRef<HTMLDivElement>(null);
  const spotRef = useRef<HTMLDivElement>(null);
  const motionAllowed = useMotionAllowed();

  const step = currentStep(run);
  const stepKey = `${run.tour.id}:${String(run.index)}`;
  const { n, of } = stepPosition(run);
  const element = anchor.kind === "found" ? anchor.element : null;
  const settled = anchor.kind === "found" || anchor.kind === "missing" || anchor.kind === "none";
  const missing = anchor.kind === "missing";
  const waiting = isWaiting(run);

  const [geometry, setGeometry] = useState<Geometry | null>(null);
  const lostRef = useRef(onAnchorLost);
  lostRef.current = onAnchorLost;

  // Measure the anchor, the card and the viewport, and again whenever any of
  // them can have moved: a resize, a scroll anywhere, a size change, or the
  // page's content shifting under a mutation. Synchronous, so a scroll
  // repositions in the frame it happens.
  useLayoutEffect(() => {
    const measure = () => {
      if (element && (!element.isConnected || !isRendered(element))) {
        lostRef.current();
        return;
      }
      const card = cardRef.current;
      const next: Geometry = {
        viewport: viewportSize(),
        anchor: element ? boxOf(element) : null,
        card: card
          ? { width: card.offsetWidth, height: card.offsetHeight }
          : { width: 0, height: 0 },
      };
      setGeometry((previous) => (previous && sameGeometry(previous, next) ? previous : next));
    };
    measure();
    window.addEventListener("resize", measure);
    window.addEventListener("scroll", measure, { capture: true, passive: true });
    // A busy page mutates constantly (a poll re-rendering a table), so a
    // mutation re-measures at most once a frame.
    let frame: number | null = null;
    const mutations = new MutationObserver(() => {
      if (frame !== null) return;
      frame = requestAnimationFrame(() => {
        frame = null;
        measure();
      });
    });
    mutations.observe(document.body, { childList: true, subtree: true, attributes: true });
    let sizes: ResizeObserver | null = null;
    if (typeof ResizeObserver !== "undefined") {
      sizes = new ResizeObserver(measure);
      if (element) sizes.observe(element);
      if (cardRef.current) sizes.observe(cardRef.current);
    }
    return () => {
      window.removeEventListener("resize", measure);
      window.removeEventListener("scroll", measure, { capture: true });
      if (frame !== null) cancelAnimationFrame(frame);
      mutations.disconnect();
      sizes?.disconnect();
    };
  }, [element, stepKey, missing]);

  const spot =
    geometry && geometry.anchor && element
      ? spotlightBox(geometry.anchor, geometry.viewport)
      : null;
  const layout: CoachLayout | null = geometry
    ? coachLayout(element ? spot : null, geometry.card, geometry.viewport)
    : null;
  const visible = settled && layout !== null;

  // A sheet is fixed across the screen's edge, so whatever the page has under
  // it could never be scrolled clear: on a phone, the source wizard's own
  // buttons sat under it for good (#1406). While a sheet is open the page is
  // padded by the sheet's height on that edge, so everything can be reached.
  const sheetEdge = layout?.mode === "sheet" && visible ? layout.edge : null;
  const sheetHeight = geometry?.card.height ?? 0;
  useLayoutEffect(() => {
    if (sheetEdge === null || sheetHeight === 0) return;
    const side = sheetEdge === "bottom" ? "paddingBottom" : "paddingTop";
    const before = document.body.style[side];
    document.body.style[side] = `${String(sheetHeight)}px`;
    return () => {
      document.body.style[side] = before;
    };
  }, [sheetEdge, sheetHeight]);

  // The spotlight's move between two anchors: FLIP, by transform alone, and
  // only when a pointer asked for the step and motion is allowed.
  const lastShown = useRef<{ key: string; box: Box } | null>(null);
  useLayoutEffect(() => {
    const node = spotRef.current;
    if (!spot || !node) return;
    const last = lastShown.current;
    lastShown.current = { key: stepKey, box: spot };
    if (!last || last.key === stepKey) return;
    if (run.input !== "pointer" || !motionAllowed || typeof node.animate !== "function") return;
    node.animate(spotlightKeyframes(last.box, spot), {
      duration: SPOTLIGHT_MS,
      easing: EASE_EMPHASIZED,
      id: "tour-spotlight",
    });
  }, [spot, stepKey, run.input, motionAllowed]);

  // Focus moves into the coachmark once per step, when it is on screen.
  const focusedFor = useRef<string | null>(null);
  useEffect(() => {
    if (!visible || focusedFor.current === stepKey) return;
    focusedFor.current = stepKey;
    cardRef.current?.focus({ preventScroll: true });
  }, [visible, stepKey]);

  const onKeyDown = (event: React.KeyboardEvent) => {
    if (event.key === "Escape") {
      event.preventDefault();
      onExit();
    } else if (event.key === "ArrowRight" && (!waiting || missing)) {
      event.preventDefault();
      onNext("keyboard", missing);
    } else if (event.key === "ArrowLeft" && run.index > 0) {
      event.preventDefault();
      onBack("keyboard");
    }
  };

  const placed: { className: string; style?: React.CSSProperties } =
    layout?.mode === "popover"
      ? {
          className: "w-80 max-w-[calc(100vw-2rem)] rounded-lg border",
          style: { top: layout.top, left: layout.left },
        }
      : layout?.mode === "sheet"
        ? {
            className:
              layout.edge === "bottom"
                ? "inset-x-0 bottom-0 rounded-t-xl border-t pb-[calc(1rem+env(safe-area-inset-bottom))]"
                : "inset-x-0 top-0 rounded-b-xl border-b pt-[calc(1rem+env(safe-area-inset-top))]",
          }
        : {
            className:
              "top-1/2 left-1/2 w-96 max-w-[calc(100vw-2rem)] -translate-x-1/2 -translate-y-1/2 rounded-lg border",
          };

  return (
    <>
      {spot && visible && (
        <div
          ref={spotRef}
          aria-hidden
          data-testid="tour-spotlight"
          className="ring-foreground/40 pointer-events-none fixed top-0 left-0 z-60 rounded-md ring-[200vmax]"
          style={{
            width: spot.width,
            height: spot.height,
            transform: `translate(${String(spot.left)}px, ${String(spot.top)}px)`,
            transformOrigin: "0 0",
          }}
        />
      )}
      <div
        ref={cardRef}
        role="dialog"
        aria-modal="false"
        aria-labelledby={titleId}
        aria-describedby={bodyId}
        tabIndex={-1}
        data-testid="tour-coachmark"
        data-layout={
          layout?.mode === "sheet" ? `sheet-${layout.edge}` : (layout?.mode ?? "pending")
        }
        data-step={step.id}
        onKeyDown={onKeyDown}
        className={cn(
          "bg-popover text-popover-foreground fixed z-60 flex flex-col gap-2 p-4 shadow-lg outline-none",
          placed.className,
          !visible && "invisible",
        )}
        style={placed.style}
      >
        {!step.closing && (
          <p
            className="text-muted-foreground text-xs font-medium tabular-nums"
            data-testid="tour-position"
          >
            Step {n} of {of}
          </p>
        )}
        <h2 id={titleId} className="text-base leading-snug font-semibold">
          {step.title}
        </h2>
        <p id={bodyId} className="text-muted-foreground text-sm">
          {step.body}
        </p>
        {missing && (
          <p className="text-sm font-medium" data-testid="tour-missing">
            This part isn&apos;t on screen right now.
          </p>
        )}
        {waiting && !missing && (
          <p id={waitId} className="text-sm" data-testid="tour-waiting">
            {step.waiting ?? "Do this to carry on."}
          </p>
        )}
        {waiting && step.skipAhead && onJump && (
          <Button
            variant="link"
            className="self-start px-0"
            data-testid="tour-skip-ahead"
            onClick={(event) => {
              if (step.skipAhead) onJump(step.skipAhead.to, inputOf(event));
            }}
          >
            {step.skipAhead.label}
          </Button>
        )}
        <div className="flex items-center gap-2 pt-2">
          <Button variant="ghost" onClick={onExit} data-testid="tour-exit">
            Exit
          </Button>
          <span className="flex-1" />
          {run.index > 0 && (
            <Button
              variant="outline"
              onClick={(event) => {
                onBack(inputOf(event));
              }}
              data-testid="tour-back"
            >
              Back
            </Button>
          )}
          {missing && waiting ? (
            <Button
              onClick={(event) => {
                onNext(inputOf(event), true);
              }}
              data-testid="tour-skip"
            >
              Skip
            </Button>
          ) : (
            <Button
              disabled={waiting}
              aria-describedby={waiting ? waitId : undefined}
              onClick={(event) => {
                onNext(inputOf(event));
              }}
              data-testid="tour-next"
            >
              {nextLabel(run)}
            </Button>
          )}
        </div>
      </div>
    </>
  );
}
