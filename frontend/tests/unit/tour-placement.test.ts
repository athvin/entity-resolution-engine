import { describe, expect, it } from "vitest";

import {
  boxMoved,
  coachLayout,
  GAP,
  MARGIN,
  SHEET_BELOW,
  sheetEdge,
  spotlightBox,
  spotlightKeyframes,
} from "@/lib/tour/placement";

const DESKTOP = { width: 1440, height: 900 };
const PHONE = { width: 390, height: 844 };
const CARD = { width: 320, height: 180 };

describe("spotlightBox", () => {
  it("pads the anchor", () => {
    expect(spotlightBox({ top: 100, left: 200, width: 50, height: 20 }, DESKTOP, 6)).toEqual({
      top: 94,
      left: 194,
      width: 62,
      height: 32,
    });
  });

  it("stays inside the viewport", () => {
    expect(spotlightBox({ top: 2, left: 1420, width: 40, height: 20 }, DESKTOP, 6)).toEqual({
      top: 0,
      left: 1414,
      width: 26,
      height: 28,
    });
  });

  it("collapses to nothing rather than go negative for an anchor off screen", () => {
    const box = spotlightBox({ top: 2000, left: 10, width: 40, height: 20 }, DESKTOP, 6);
    expect(box.height).toBe(0);
  });
});

describe("sheetEdge", () => {
  it("sits at the bottom without an anchor", () => {
    expect(sheetEdge(null, 200, PHONE)).toBe("bottom");
  });

  it("sits at the bottom when the anchor is clear of it", () => {
    expect(sheetEdge({ top: 300, left: 0, width: 100, height: 40 }, 200, PHONE)).toBe("bottom");
  });

  it("moves to the top for an anchor in the bottom tab bar", () => {
    expect(sheetEdge({ top: 788, left: 0, width: 97, height: 56 }, 200, PHONE)).toBe("top");
  });

  it("covers less of an anchor that neither edge can leave clear", () => {
    // Covered 100px by a bottom sheet (bottom 744 > 644) and 150px by a top one.
    expect(sheetEdge({ top: 50, left: 0, width: 300, height: 694 }, 200, PHONE)).toBe("bottom");
    expect(sheetEdge({ top: 150, left: 0, width: 300, height: 694 }, 200, PHONE)).toBe("top");
  });
});

describe("coachLayout", () => {
  it("is a sheet on a phone, with or without an anchor", () => {
    expect(coachLayout(null, CARD, PHONE)).toEqual({ mode: "sheet", edge: "bottom" });
    expect(coachLayout({ top: 790, left: 0, width: 97, height: 54 }, CARD, PHONE)).toEqual({
      mode: "sheet",
      edge: "top",
    });
    expect(coachLayout(null, CARD, { width: SHEET_BELOW, height: 800 })).toEqual({
      mode: "centred",
    });
  });

  it("is centred on a desktop without an anchor", () => {
    expect(coachLayout(null, CARD, DESKTOP)).toEqual({ mode: "centred" });
  });

  it("goes below the anchor, centred on it, when there is room", () => {
    expect(coachLayout({ top: 100, left: 600, width: 100, height: 40 }, CARD, DESKTOP)).toEqual({
      mode: "popover",
      side: "bottom",
      top: 140 + GAP,
      left: 650 - 160,
    });
  });

  it("goes above when there is no room below", () => {
    expect(coachLayout({ top: 800, left: 600, width: 100, height: 40 }, CARD, DESKTOP)).toEqual({
      mode: "popover",
      side: "top",
      top: 800 - GAP - 180,
      left: 490,
    });
  });

  it("goes to the right of a tall anchor, then to its left", () => {
    const tall = { top: 60, left: 0, width: 208, height: 830 };
    expect(coachLayout(tall, CARD, DESKTOP)).toMatchObject({
      mode: "popover",
      side: "right",
      left: 208 + GAP,
    });
    const tallRight = { top: 60, left: 1200, width: 240, height: 830 };
    expect(coachLayout(tallRight, CARD, DESKTOP)).toMatchObject({
      mode: "popover",
      side: "left",
      left: 1200 - GAP - 320,
    });
  });

  it("keeps the card inside the margins along the other axis", () => {
    expect(coachLayout({ top: 100, left: 0, width: 40, height: 40 }, CARD, DESKTOP)).toMatchObject({
      left: MARGIN,
    });
    expect(
      coachLayout({ top: 100, left: 1420, width: 20, height: 40 }, CARD, DESKTOP),
    ).toMatchObject({ left: 1440 - 320 - MARGIN });
  });

  it("falls back to the bottom corner when no side has room", () => {
    const huge = { top: 0, left: 0, width: 1440, height: 900 };
    expect(coachLayout(huge, CARD, DESKTOP)).toEqual({
      mode: "popover",
      side: "bottom",
      top: 900 - 180 - MARGIN,
      left: 1440 - 320 - MARGIN,
    });
  });
});

describe("boxMoved", () => {
  const box = { top: 10, left: 10, width: 10, height: 10 };

  it("ignores sub-pixel noise and sees a real move", () => {
    expect(boxMoved(box, { ...box, top: 10.4 })).toBe(false);
    expect(boxMoved(box, { ...box, left: 12 })).toBe(true);
    expect(boxMoved(box, { ...box, height: 30 })).toBe(true);
  });

  it("treats appearing and disappearing as a move", () => {
    expect(boxMoved(null, null)).toBe(false);
    expect(boxMoved(box, null)).toBe(true);
    expect(boxMoved(null, box)).toBe(true);
  });
});

describe("spotlightKeyframes", () => {
  it("starts over the old box and ends on the new one, by transform alone", () => {
    const frames = spotlightKeyframes(
      { top: 10, left: 20, width: 100, height: 40 },
      { top: 300, left: 400, width: 50, height: 20 },
    );
    expect(frames).toEqual([
      { transform: "translate(20px, 10px) scale(2, 2)" },
      { transform: "translate(400px, 300px) scale(1, 1)" },
    ]);
    expect(frames.every((frame) => Object.keys(frame).join() === "transform")).toBe(true);
  });

  it("does not divide by a zero-sized target", () => {
    expect(
      spotlightKeyframes(
        { top: 0, left: 0, width: 10, height: 10 },
        { top: 0, left: 0, width: 0, height: 0 },
      )[0],
    ).toEqual({ transform: "translate(0px, 0px) scale(1, 1)" });
  });
});
