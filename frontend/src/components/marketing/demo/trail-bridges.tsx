"use client";

import { useEffect, useRef, useState, type RefObject } from "react";
import { FlowPath, useFlowMotion } from "./flow-motion";
import type { RecordState } from "./record-marks";
import type { SourceName } from "./source-logo";
import { roundedTrail } from "./trail-path";

/** `over`: the bridge crosses its target's fill instead of passing under it. */
type Bridge = {
  id: string;
  d: string;
  passage: string;
  kind?: RecordState | undefined;
  over?: boolean | undefined;
};

/** Connect the real exit and entry ports across section boundaries. The gutter
 * is part of the page layout; the path never runs through a heading or control. */
export function TrailBridges({
  story,
  revision,
  paused,
  count,
  sources,
}: {
  story: RefObject<HTMLDivElement | null>;
  revision: string;
  paused: boolean;
  count: number;
  /** The selected sources, which the raw records carry until reconcile. */
  sources: readonly SourceName[];
}) {
  const host = useRef<HTMLDivElement>(null);
  const [bridges, setBridges] = useState<Bridge[]>([]);
  const { ready, reduced } = useFlowMotion(
    host,
    paused,
    `${String(count)}-${bridges.map((b) => b.d).join("|")}`,
  );
  useEffect(() => {
    const root = story.current;
    if (!root) return;
    const measure = () => {
      const bounds = root.getBoundingClientRect();
      const gutter = Math.max(8, (bounds.width - 1280) / 2 - 24);
      // Raw records carry their source into the dataset and dedupe; from
      // reconcile on, the trail carries one golden mark into the golden record.
      // The organization box has no wire of its own out, so the record that
      // enters it crosses its fill on the way to the dedupe trail.
      const pairs: [string, string, boolean, RecordState?, boolean?][] = [
        ['[data-node="delivery"]', "[data-trail-organization]", false, "dirty", true],
        ["[data-trail-organization]", '[data-node="standardize"]', false, "dirty"],
        ['[data-node="reconcile"]', '[data-node="golden"]', false, "golden"],
        ['[data-node="output-1"]', "[data-audit-entry]", false],
        ["[data-audit-exit]", '[data-testid="usage-flow"]', true],
      ];
      const next: Bridge[] = [];
      for (const [from, to, right, kind, over] of pairs) {
        const a = root.querySelector(from)?.getBoundingClientRect();
        const b = root.querySelector(to)?.getBoundingClientRect();
        if (!a || !b) continue;
        const x1 = a.x + a.width / 2 - bounds.x;
        const y1 = a.bottom - bounds.y;
        const x2 = b.x + b.width / 2 - bounds.x;
        const y2 = b.top - bounds.y;
        const rail = right ? bounds.width - gutter : gutter;
        const edge = right ? a.right - bounds.x + 16 : x1;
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
        next.push({
          id: from,
          kind,
          over,
          d: roundedTrail([...lead, [rail, y2 - 16], [x2, y2 - 16], [x2, y2]]),
          passage: ` V${String(y2 + Math.max(b.height, 16))}`,
        });
      }
      setBridges((old) => (JSON.stringify(old) === JSON.stringify(next) ? old : next));
    };
    const observer = new ResizeObserver(measure);
    observer.observe(root);
    root
      .querySelectorAll(
        '.story-section, .trail-diagram, [data-trail-organization], .story-audit-stage, [data-testid="usage-flow"]',
      )
      .forEach((el) => {
        observer.observe(el);
      });
    window.addEventListener("resize", measure);
    measure();
    return () => {
      observer.disconnect();
      window.removeEventListener("resize", measure);
    };
  }, [story, revision]);
  return (
    <div
      ref={host}
      className="trail-bridges dz-demo"
      data-still={!ready || reduced}
      aria-hidden="true"
      data-testid="trail-bridges"
    >
      {/* The layers stack by z-index, not by order; the crossing layer comes
          first so the first bridge in the DOM stays delivery -> organization. */}
      {[true, false].map((over) => (
        <div key={String(over)} className={over ? "story-wires trail-bridges-over" : "story-wires"}>
          {bridges
            .filter((b) => Boolean(b.over) === over)
            .map((b) => (
              <FlowPath
                html
                key={b.id}
                d={b.d}
                passage={b.passage}
                count={count}
                duration={10000}
                start={0}
                travel={0.98}
                kind={b.kind}
                sources={b.kind === "golden" ? undefined : sources}
                ticks={sources.length}
              />
            ))}
        </div>
      ))}
    </div>
  );
}
