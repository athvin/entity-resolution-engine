/** A measured box, in the coordinates of the diagram that draws the wire. */
export type Box = { left: number; top: number; right: number; bottom: number };

const n = (value: number) => String(Math.round(value * 100) / 100);

/** Ease the direction change at each bend without changing the measured ports. */
export function roundedTrail(points: [number, number][], maxRadius = 12) {
  const route = points.filter(
    (point, index) =>
      index === 0 || point[0] !== points[index - 1]?.[0] || point[1] !== points[index - 1]?.[1],
  );
  const first = route[0];
  if (!first) return "";
  let d = `M${n(first[0])} ${n(first[1])}`;
  for (let index = 1; index < route.length; index++) {
    const point = route[index];
    const previous = route[index - 1];
    const next = route[index + 1];
    if (!point || !previous) continue;
    if (!next) {
      d += ` L${n(point[0])} ${n(point[1])}`;
      continue;
    }
    const incoming = Math.hypot(point[0] - previous[0], point[1] - previous[1]);
    const outgoing = Math.hypot(next[0] - point[0], next[1] - point[1]);
    const radius = Math.min(maxRadius, incoming / 2, outgoing / 2);
    const x1 = point[0] - ((point[0] - previous[0]) * radius) / incoming;
    const y1 = point[1] - ((point[1] - previous[1]) * radius) / incoming;
    const x2 = point[0] + ((next[0] - point[0]) * radius) / outgoing;
    const y2 = point[1] + ((next[1] - point[1]) * radius) / outgoing;
    d += ` L${n(x1)} ${n(y1)} Q${n(point[0])} ${n(point[1])} ${n(x2)} ${n(y2)}`;
  }
  return d;
}

/**
 * The wire from a source button to the card its records arrive in. It starts
 * at the middle of the button's bottom edge, so the record visibly leaves the
 * source the reader picked. A button with another button below it cannot go
 * straight down without crossing that one, so its wire drops into the gap
 * between the rows, runs along it to the nearest column gutter on the side of
 * the target, and comes down the gutter below the last row before it curves
 * in. A button on the last row curves straight in.
 *
 * Pure geometry over measured boxes: the caller measures, this draws.
 */
export function sourceWire(button: Box, buttons: readonly Box[], target: Box): string {
  const x1 = (button.left + button.right) / 2;
  const y1 = button.bottom;
  const x2 = (target.left + target.right) / 2;
  const y2 = target.top;
  const overlapsColumn = (other: Box) => other.left < button.right && other.right > button.left;
  const below = buttons.filter(
    (other) => other !== button && overlapsColumn(other) && other.top >= button.bottom - 1,
  );
  const curve = (x: number, y: number) => {
    const mid = (y + y2) / 2;
    return ` C${n(x)} ${n(mid)} ${n(x2)} ${n(mid)} ${n(x2)} ${n(y2)}`;
  };
  if (!below.length) return `M${n(x1)} ${n(y1)}${curve(x1, y1)}`;

  const nextTop = Math.min(...below.map((other) => other.top));
  const rowGap = nextTop - button.bottom;
  const lane = button.bottom + rowGap / 2;
  // The gutter on the target's side: halfway to the neighbour in this row,
  // or as far outside the edge column as the rows are apart.
  const toRight = x1 <= x2;
  const sameRow = buttons.filter(
    (other) => other !== button && other.top < button.bottom && other.bottom > button.top,
  );
  const neighbour = toRight
    ? sameRow.filter((other) => other.left >= button.right).sort((a, b) => a.left - b.left)[0]
    : sameRow.filter((other) => other.right <= button.left).sort((a, b) => b.right - a.right)[0];
  const gutter = toRight
    ? neighbour
      ? (button.right + neighbour.left) / 2
      : button.right + rowGap / 2
    : neighbour
      ? (button.left + neighbour.right) / 2
      : button.left - rowGap / 2;
  const floor = Math.max(...buttons.map((other) => other.bottom), button.bottom);
  const exit = floor + Math.min(12, Math.max(0, (y2 - floor) / 3));
  const route = roundedTrail(
    [
      [x1, y1],
      [x1, lane],
      [gutter, lane],
      [gutter, exit],
    ],
    6,
  );
  return route + curve(gutter, exit);
}

/** The shared gutter between panels, measured in the drawing layer's coordinates. */
export function bridgePath(
  from: DOMRectReadOnly,
  to: DOMRectReadOnly,
  page: DOMRectReadOnly,
  bounds: DOMRectReadOnly,
  right = false,
) {
  const x1 = from.x + from.width / 2 - bounds.x;
  const y1 = from.bottom - bounds.y;
  const x2 = to.x + to.width / 2 - bounds.x;
  const y2 = to.top - bounds.y;
  const gutter = Math.max(8, (page.width - 1280) / 2 - 24);
  const rail = (right ? page.right - gutter : page.left + gutter) - bounds.x;
  const edge = right ? from.right - bounds.x + 16 : x1;
  // An audit exit first moves right to clear its own labels.
  const lead: [number, number][] = right
    ? [
        [x1, y1],
        [edge, y1],
        [edge, y1 + 16],
        [rail, y1 + 16],
      ]
    : [
        [x1, y1],
        [x1, y1 + 12],
        [rail, y1 + 12],
      ];
  return {
    d: roundedTrail([...lead, [rail, y2 - 16], [x2, y2 - 16], [x2, y2]]),
    passage: ` V${String(y2 + Math.max(to.height, 16))}`,
  };
}
