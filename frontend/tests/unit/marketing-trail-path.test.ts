import { describe, expect, it } from "vitest";

import { sourceWire, type Box } from "@/components/marketing/demo/trail-path";

/** A 4 x 2 picker like home's desktop one: 220px buttons, 20px gaps. */
function grid(columns: number, rows: number, width = 220, height = 62, gap = 20): Box[] {
  return Array.from({ length: columns * rows }, (_, index) => {
    const left = (index % columns) * (width + gap);
    const top = Math.floor(index / columns) * (height + gap);
    return { left, top, right: left + width, bottom: top + height };
  });
}

const box = (left: number, top: number, right: number, bottom: number): Box => ({
  left,
  top,
  right,
  bottom,
});

/** Every point the wire visits, from its M, L, Q and C commands. */
function points(d: string): [number, number][] {
  const numbers = d.match(/-?\d+(?:\.\d+)?/g)?.map(Number) ?? [];
  const out: [number, number][] = [];
  for (let index = 0; index + 1 < numbers.length; index += 2) {
    out.push([numbers[index] ?? 0, numbers[index + 1] ?? 0]);
  }
  return out;
}

/** Sample the polyline through those points and report any inside a box. */
function crosses(d: string, boxes: Box[]): boolean {
  const route = points(d);
  for (let index = 1; index < route.length; index++) {
    const [ax, ay] = route[index - 1] ?? [0, 0];
    const [bx, by] = route[index] ?? [0, 0];
    for (let step = 0; step <= 20; step++) {
      const x = ax + ((bx - ax) * step) / 20;
      const y = ay + ((by - ay) * step) / 20;
      if (boxes.some((b) => x > b.left + 1 && x < b.right - 1 && y > b.top + 1 && y < b.bottom - 1))
        return true;
    }
  }
  return false;
}

describe("a source's wire", () => {
  const buttons = grid(4, 2);
  const target = box(240, 300, 720, 420);

  it("starts at the middle of its button's bottom edge and ends at the card", () => {
    for (const button of buttons) {
      const route = points(sourceWire(button, buttons, target));
      expect(route[0]).toEqual([(button.left + button.right) / 2, button.bottom]);
      expect(route.at(-1)).toEqual([480, 300]);
    }
  });

  it("never runs through another button on its way down", () => {
    for (const button of buttons) {
      const others = buttons.filter((other) => other !== button);
      expect(crosses(sourceWire(button, buttons, target), others)).toBe(false);
    }
  });

  it("takes the gutter on the card's side", () => {
    const [first, , , last] = buttons;
    if (!first || !last) throw new Error("grid");
    // Column 0 turns right into the gap before column 1; column 3 turns left.
    expect(points(sourceWire(first, buttons, target))).toContainEqual([230, 72]);
    expect(points(sourceWire(last, buttons, target))).toContainEqual([710, 72]);
  });

  it("goes straight in from the last row", () => {
    const bottom = buttons[5];
    if (!bottom) throw new Error("grid");
    expect(sourceWire(bottom, buttons, target)).toMatch(/^M350 144 C350 222 480 222 480 300$/);
  });

  it("works for a phone's two columns", () => {
    const phone = grid(2, 4, 170, 48, 16);
    const card = box(0, 300, 356, 400);
    for (const button of phone) {
      const others = phone.filter((other) => other !== button);
      expect(crosses(sourceWire(button, phone, card), others)).toBe(false);
    }
  });
});
