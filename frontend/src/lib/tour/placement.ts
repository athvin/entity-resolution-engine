/**
 * Where the spotlight and the coachmark go, as arithmetic on rectangles, so
 * every placement rule is unit-tested without a browser (#1405).
 *
 * Coordinates are viewport pixels, as `getBoundingClientRect` reports them:
 * both layers are `position: fixed`.
 */

export interface Box {
  top: number;
  left: number;
  width: number;
  height: number;
}

export interface Size {
  width: number;
  height: number;
}

/** Below this viewport width the coachmark is a sheet across the screen's
 * edge rather than a card beside the anchor: Tailwind's `sm`, so a 390px
 * phone is well inside it. */
export const SHEET_BELOW = 640;
/** Between the anchor and the card. */
export const GAP = 12;
/** Kept clear at the viewport's edges. */
export const MARGIN = 16;
/** Breathing room the spotlight leaves around its anchor. */
export const SPOTLIGHT_PAD = 6;

export type CoachLayout =
  | { mode: "popover"; side: "top" | "bottom" | "left" | "right"; top: number; left: number }
  | { mode: "sheet"; edge: "top" | "bottom" }
  | { mode: "centred" };

function clamp(value: number, low: number, high: number): number {
  // A card wider than the room left between the margins pins to the low edge
  // rather than producing a negative range.
  return Math.max(low, Math.min(value, Math.max(low, high)));
}

/** The anchor, padded, and kept on screen. */
export function spotlightBox(anchor: Box, viewport: Size, pad: number = SPOTLIGHT_PAD): Box {
  const left = Math.max(anchor.left - pad, 0);
  const top = Math.max(anchor.top - pad, 0);
  const right = Math.min(anchor.left + anchor.width + pad, viewport.width);
  const bottom = Math.min(anchor.top + anchor.height + pad, viewport.height);
  return { top, left, width: Math.max(right - left, 0), height: Math.max(bottom - top, 0) };
}

/**
 * Which edge a phone's sheet sits on, so that it never covers the anchor.
 *
 * The bottom is the default, where a thumb is. When the anchor is down there
 * itself (the bottom tab bar is the standing case: it is fixed, so scrolling
 * cannot lift it clear), the sheet goes to the top instead. When neither edge
 * leaves the anchor clear, the edge that covers less of it wins.
 */
export function sheetEdge(
  anchor: Box | null,
  sheetHeight: number,
  viewport: Size,
): "top" | "bottom" {
  if (anchor === null) return "bottom";
  const anchorBottom = anchor.top + anchor.height;
  const coveredByBottom = anchorBottom - (viewport.height - sheetHeight);
  if (coveredByBottom <= 0) return "bottom";
  const coveredByTop = sheetHeight - anchor.top;
  if (coveredByTop <= 0) return "top";
  return coveredByTop < coveredByBottom ? "top" : "bottom";
}

/**
 * Where the coachmark goes.
 *
 * - **A phone** (narrower than {@link SHEET_BELOW}) gets a sheet on the edge
 *   {@link sheetEdge} picks — with or without an anchor.
 * - **No anchor** (an introduction, or the anchor is not on screen) is
 *   centred.
 * - **Otherwise** a card beside the anchor: below it, else above, else to its
 *   right, else its left, centred on it along the other axis and kept inside
 *   the margins. When no side has room (an anchor nearly the size of the
 *   viewport), the card sits in the bottom corner rather than off screen.
 */
export function coachLayout(anchor: Box | null, card: Size, viewport: Size): CoachLayout {
  if (viewport.width < SHEET_BELOW) {
    return { mode: "sheet", edge: sheetEdge(anchor, card.height, viewport) };
  }
  if (anchor === null) return { mode: "centred" };

  const anchorRight = anchor.left + anchor.width;
  const anchorBottom = anchor.top + anchor.height;
  const maxLeft = viewport.width - card.width - MARGIN;
  const maxTop = viewport.height - card.height - MARGIN;
  const alignedLeft = clamp(anchor.left + anchor.width / 2 - card.width / 2, MARGIN, maxLeft);
  const alignedTop = clamp(anchor.top + anchor.height / 2 - card.height / 2, MARGIN, maxTop);

  const below = anchorBottom + GAP;
  if (below + card.height <= viewport.height - MARGIN) {
    return { mode: "popover", side: "bottom", top: below, left: alignedLeft };
  }
  const above = anchor.top - GAP - card.height;
  if (above >= MARGIN) {
    return { mode: "popover", side: "top", top: above, left: alignedLeft };
  }
  const right = anchorRight + GAP;
  if (right + card.width <= viewport.width - MARGIN) {
    return { mode: "popover", side: "right", top: alignedTop, left: right };
  }
  const left = anchor.left - GAP - card.width;
  if (left >= MARGIN) {
    return { mode: "popover", side: "left", top: alignedTop, left };
  }
  return {
    mode: "popover",
    side: "bottom",
    top: Math.max(maxTop, MARGIN),
    left: Math.max(maxLeft, MARGIN),
  };
}

/** Whether two boxes differ by more than half a pixel anywhere: the
 * threshold below which a re-measure is noise, not a move. */
export function boxMoved(a: Box | null, b: Box | null): boolean {
  if (a === null || b === null) return a !== b;
  return (
    Math.abs(a.top - b.top) > 0.5 ||
    Math.abs(a.left - b.left) > 0.5 ||
    Math.abs(a.width - b.width) > 0.5 ||
    Math.abs(a.height - b.height) > 0.5
  );
}

/**
 * The keyframes that move the spotlight from `from` to `to` by transform
 * alone (FLIP): the element already has `to`'s size and position, and the
 * first frame scales and translates it back over `from`. The origin is the
 * top-left corner, which `translate` then places.
 */
export function spotlightKeyframes(from: Box, to: Box): Keyframe[] {
  const sx = to.width > 0 ? from.width / to.width : 1;
  const sy = to.height > 0 ? from.height / to.height : 1;
  return [
    {
      transform: `translate(${String(from.left)}px, ${String(from.top)}px) scale(${String(sx)}, ${String(sy)})`,
    },
    { transform: `translate(${String(to.left)}px, ${String(to.top)}px) scale(1, 1)` },
  ];
}
