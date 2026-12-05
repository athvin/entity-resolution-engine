"use client";

import { useEffect, useRef, useState, type CSSProperties } from "react";

import { RecordMark } from "./record-marks";
import type { SourceName } from "./source-logo";

/** Where each source mark rests: up to four a row, centred on the golden mark's line. */
const MARK = 24;
const PITCH = 28;
const GOLDEN_X = 4 * PITCH + 52;
const MID_Y = PITCH;

function restingPlace(index: number, count: number) {
  const rows = count > 4 ? 2 : 1;
  const row = Math.floor(index / 4);
  const column = index % 4;
  const y = rows === 1 ? MID_Y : MID_Y - PITCH / 2 + row * PITCH;
  return { x: column * PITCH + MARK / 2, y };
}

/**
 * The reconcile step's hand-off, in the hero's grammar: the selected sources'
 * marks (each a cleaned circle carrying its source) draw together and become
 * one golden mark, ringed with a tick for each source, which the trail then
 * carries into the golden record card.
 *
 * Its normal styles are the poster: marks, an arrow, the golden mark. That is
 * what reduced motion, no JavaScript and the visual baseline see. The loop is
 * layered on in story.css only under `prefers-reduced-motion: no-preference`,
 * and only once this has hydrated and is on screen and the pipeline is not
 * paused (`data-playing`); off screen it holds its frame. Transform and
 * opacity only, six keyframes per element (#1220).
 */
export function MarkCollapse({ sources, paused }: { sources: SourceName[]; paused: boolean }) {
  const host = useRef<HTMLDivElement>(null);
  const [visible, setVisible] = useState<boolean | null>(null);
  // Nothing renders without a source, so the observer re-attaches when the
  // first one is picked again.
  const shown = sources.length > 0;
  useEffect(() => {
    const node = host.current;
    if (!node) return;
    const observer = new IntersectionObserver(
      ([entry]) => {
        setVisible(entry?.isIntersecting ?? false);
      },
      { rootMargin: "80px" },
    );
    observer.observe(node);
    return () => {
      observer.disconnect();
    };
  }, [shown]);
  const playing = visible === null ? undefined : String(visible && !paused);
  if (!shown) return null;
  return (
    <div
      ref={host}
      className="trail-collapse"
      data-testid="mark-collapse"
      data-playing={playing}
      aria-hidden="true"
    >
      {sources.map((name, index) => {
        const place = restingPlace(index, sources.length);
        return (
          <span
            key={name}
            className="trail-collapse-source"
            data-collapse-source={name}
            style={
              {
                left: place.x - MARK / 2,
                top: place.y - MARK / 2,
                "--dx": `${String(GOLDEN_X - place.x)}px`,
                "--dy": `${String(MID_Y - place.y)}px`,
              } as CSSProperties
            }
          >
            <RecordMark kind="standardized" source={name} size={MARK} />
          </span>
        );
      })}
      <span className="trail-collapse-arrow" style={{ left: 4 * PITCH + 4, top: MID_Y }} />
      <span
        className="trail-collapse-golden"
        data-collapse-golden
        style={{ left: GOLDEN_X - 22, top: MID_Y - 22 }}
      >
        <RecordMark kind="golden" ticks={sources.length} size={44} />
      </span>
    </div>
  );
}
