"use client";

import { useEffect, useRef, useState, type RefObject } from "react";
import { FlowPath, useFlowMotion } from "./flow-motion";
import type { RecordState } from "./record-marks";
import type { SourceName } from "./source-logo";
import { bridgePath } from "./trail-path";

const DELIVERY = '[data-node="delivery"]';

type Bridge = { id: string; d: string; passage: string; kind?: RecordState | undefined };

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
      // Raw records carry their source into the dataset and dedupe; from
      // reconcile on, the trail carries one golden mark into the golden record.
      const pairs: [string, string, boolean, RecordState?][] = [
        [DELIVERY, "[data-trail-organization]", false, "dirty"],
        ["[data-trail-organization]", '[data-node="standardize"]', false, "dirty"],
        ['[data-node="reconcile"]', '[data-node="golden"]', false, "golden"],
        ['[data-node="output-1"]', "[data-audit-entry]", false],
        ["[data-audit-exit]", '[data-testid="usage-flow"]', true],
      ];
      const next: Bridge[] = [];
      for (const [from, to, right, kind] of pairs) {
        const a = root.querySelector(from)?.getBoundingClientRect();
        const b = root.querySelector(to)?.getBoundingClientRect();
        if (!a || !b) continue;
        next.push({ id: from, kind, ...bridgePath(a, b, bounds, bounds, right) });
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
      <div className="story-wires">
        {bridges.map((b) => (
          <FlowPath
            html
            key={b.id}
            d={b.d}
            passage={b.passage}
            // Source marks already travel this first bridge on their way out of the legend.
            count={b.id === DELIVERY ? 0 : count}
            duration={10000}
            start={0}
            travel={0.98}
            kind={b.kind}
            sources={b.kind === "golden" ? undefined : sources}
            ticks={sources.length}
          />
        ))}
      </div>
    </div>
  );
}
