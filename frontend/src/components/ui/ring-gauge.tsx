import { useId, type ReactNode } from "react";

/**
 * A share of a whole as an arc, with the figure in the middle. The arc is
 * decoration for assistive tech: the figure and the label beside it already
 * say everything it does.
 *
 * `quiet` draws the arc in the plain ink, for the rings that stand beside the
 * one that matters.
 */
export function RingGauge({
  share,
  quiet = false,
  children,
}: {
  /** 0..1 */
  share: number;
  quiet?: boolean;
  children: ReactNode;
}) {
  const id = useId();
  const drawn = Math.min(Math.max(share, 0), 1) * 100;
  return (
    <span className="relative flex aspect-square w-full max-w-32 items-center justify-center">
      <svg viewBox="0 0 100 100" className="absolute inset-0 size-full -rotate-90" aria-hidden>
        <defs>
          <linearGradient id={id} x1="1" y1="0" x2="0" y2="1">
            <stop offset="0" stopColor={quiet ? "var(--muted-foreground)" : "var(--brand)"} />
            <stop offset="1" stopColor={quiet ? "var(--foreground)" : "var(--brand-ink)"} />
          </linearGradient>
        </defs>
        <circle cx="50" cy="50" r="45" fill="none" strokeWidth="6" stroke="var(--border)" />
        {drawn > 0 && (
          <circle
            cx="50"
            cy="50"
            r="45"
            fill="none"
            strokeWidth="6"
            strokeLinecap="round"
            stroke={`url(#${id})`}
            pathLength={100}
            strokeDasharray={`${String(drawn)} 100`}
          />
        )}
      </svg>
      <span className="relative">{children}</span>
    </span>
  );
}
