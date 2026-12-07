import { SourceGlyph, type SourceName } from "./source-logo";

/**
 * Shape carries the stage and the glyph inside it carries the source, so both
 * read in grayscale: a record is a dashed diamond while raw, a circle once
 * cleaned, a pair once matched, and one filled golden mark once resolved,
 * ringed with a tick for each source it came from. These are data marks, not
 * logos; the source buttons keep the only brand colour (landing-page skill).
 */
export const RECORD_STATES = {
  dirty: { label: "Raw", detail: "Original values, before normalization" },
  standardized: { label: "Cleaned", detail: "Consistent fields and formats" },
  matched: { label: "Matched", detail: "Evidence links records to the same entity" },
  deduped: { label: "Deduped", detail: "Linked records consolidated into one entity" },
  golden: { label: "Golden", detail: "One golden record, a tick for each source it came from" },
  alone: { label: "Alone", detail: "No match: preserved as a separate entity" },
} as const;
export type RecordState = keyof typeof RECORD_STATES;

/** The legend's four stages, in the order a record passes through them. */
export const STAGE_KEY = ["dirty", "standardized", "matched", "golden"] as const;

const OUTLINE = { fill: "var(--background)", stroke: "currentColor", strokeWidth: 1.5 } as const;

/** Evenly spaced ticks around a golden mark, one per source, starting at twelve o'clock. */
export function goldenTicks(count: number, inner = 9.5, outer = 12.5) {
  return Array.from({ length: count }, (_, index) => {
    const angle = -Math.PI / 2 + (2 * Math.PI * index) / count;
    const round = (value: number) => Math.round(value * 100) / 100;
    return {
      x1: round(Math.cos(angle) * inner),
      y1: round(Math.sin(angle) * inner),
      x2: round(Math.cos(angle) * outer),
      y2: round(Math.sin(angle) * outer),
    };
  });
}

export function RecordGlyph({
  kind,
  source,
  ticks = 0,
}: {
  kind: RecordState;
  source?: SourceName | undefined;
  ticks?: number | undefined;
}) {
  switch (kind) {
    case "dirty":
      return (
        <>
          <path d="M0 -10 10 0 0 10 -10 0Z" {...OUTLINE} strokeDasharray="2 1" />
          {source && <SourceGlyph name={source} size={9} />}
        </>
      );
    case "standardized":
      return (
        <>
          <circle r="9" {...OUTLINE} />
          {source && <SourceGlyph name={source} size={10} />}
        </>
      );
    case "matched":
      return (
        <>
          <circle cx="5" r="7.5" {...OUTLINE} />
          <circle cx="-4" r="7.5" {...OUTLINE} />
          {source && <SourceGlyph name={source} size={8} x={-4} />}
        </>
      );
    case "deduped":
      return <circle r="4.5" fill="currentColor" />;
    case "golden":
      return (
        <>
          <circle r="7" fill="currentColor" />
          {goldenTicks(ticks).map((tick, index) => (
            <line
              key={index}
              {...tick}
              stroke="currentColor"
              strokeWidth="1.5"
              strokeLinecap="round"
            />
          ))}
        </>
      );
    case "alone":
      return <rect x="-4" y="-4" width="8" height="8" rx="1" {...OUTLINE} />;
  }
}

export function RecordMark({
  kind,
  source,
  ticks,
  size = 24,
}: {
  kind: RecordState;
  source?: SourceName | undefined;
  ticks?: number | undefined;
  size?: number;
}) {
  return (
    <svg
      className="dz-record-mark"
      viewBox="-13 -13 26 26"
      width={size}
      height={size}
      aria-hidden="true"
      data-mark={kind}
      data-mark-source={source}
    >
      <RecordGlyph kind={kind} source={source} ticks={ticks} />
    </svg>
  );
}
