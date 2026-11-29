import { Ban, Check, CircleDot, Minus, TriangleAlert, X, type LucideIcon } from "lucide-react";
import type { ReactNode } from "react";

import { cn } from "@/lib/utils";

/**
 * A state, said three ways at once: a glyph, a word and a colour.
 *
 * The colour is the one that can be taken away. A state colour never carries
 * meaning alone (design doc §3.3), so every tone has its own glyph and the
 * label is required: the chip reads the same in a grayscale screenshot, to a
 * colour-blind reader and to a screen reader, which hears the label and
 * nothing else.
 *
 * `negative` is "this failed" or "this argues against". It is not
 * `destructive`, which is the affordance for an action that removes
 * something; a failed run takes this chip, a delete button does not.
 */
export type StatusTone = "positive" | "caution" | "negative" | "brand" | "neutral";

const TONES: Record<StatusTone, { className: string; icon: LucideIcon }> = {
  positive: { className: "bg-positive-subtle text-positive", icon: Check },
  caution: { className: "bg-caution-subtle text-caution", icon: TriangleAlert },
  negative: { className: "bg-negative-subtle text-negative", icon: X },
  brand: { className: "bg-brand-subtle text-brand-ink", icon: CircleDot },
  neutral: { className: "bg-muted text-muted-foreground", icon: Minus },
};

export function StatusChip({
  tone,
  children,
  icon,
  className,
}: {
  tone: StatusTone;
  /** The state in words. Required: the glyph and the colour only repeat it. */
  children: ReactNode;
  /** Replaces the tone's glyph, for a state with a more exact one. */
  icon?: LucideIcon;
  className?: string;
}) {
  const Icon = icon ?? TONES[tone].icon;
  return (
    <span
      data-tone={tone}
      className={cn(
        "inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-xs font-medium whitespace-nowrap",
        TONES[tone].className,
        className,
      )}
    >
      <Icon aria-hidden="true" className="size-3 shrink-0" />
      {children}
    </span>
  );
}

const ACTIVE_JOB_STATES = new Set(["queued", "dispatching", "running", "retrying", "canceling"]);

/**
 * A job's state as a chip. The state is rendered as the word the server
 * reported, never flattened: queued, running and retrying are different
 * things to a person waiting on one.
 */
export function JobStateChip({ state }: { state: string }) {
  if (state === "succeeded") return <StatusChip tone="positive">{state}</StatusChip>;
  if (state === "failed") return <StatusChip tone="negative">{state}</StatusChip>;
  if (state === "canceled") {
    return (
      <StatusChip tone="neutral" icon={Ban}>
        {state}
      </StatusChip>
    );
  }
  if (ACTIVE_JOB_STATES.has(state)) return <StatusChip tone="brand">{state}</StatusChip>;
  return <StatusChip tone="neutral">{state}</StatusChip>;
}
