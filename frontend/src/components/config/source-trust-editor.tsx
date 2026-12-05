"use client";

import { ChevronDown, ChevronUp } from "lucide-react";

import { moveSourceTrust, trustOrder } from "@/lib/domain/config";

/**
 * Which source wins a tie of trust (#1616): the order `source_priority`
 * survivorship reads, most trusted first.
 *
 * Buttons rather than drag, for the reasons the survivorship editor gives:
 * deterministic for tests, reachable by keyboard, and identical on touch. Each
 * move rewrites the ranks the document already uses rather than renumbering,
 * so the published diff names only the sources that moved.
 */
export function SourceTrustEditor({
  ranks,
  onChange,
  disabled,
}: {
  ranks: Record<string, number>;
  onChange: (ranks: Record<string, number>) => void;
  disabled: boolean;
}) {
  const order = trustOrder(ranks);
  if (order.length < 2) return null;
  return (
    <div className="flex flex-col gap-1.5" data-testid="source-trust-editor">
      <span className="text-muted-foreground text-[11px] tracking-wide uppercase">
        Source trust — most trusted first
      </span>
      <ol className="flex flex-col gap-1">
        {order.map((source, index) => (
          <li
            key={source}
            className="flex items-center gap-2 rounded-md border px-2 py-1 text-sm"
            data-testid={`trust-${source}`}
          >
            <span className="text-muted-foreground w-5 font-mono text-xs tabular-nums">
              {index + 1}
            </span>
            <span className="min-w-0 flex-1 truncate font-medium">{source}</span>
            <button
              type="button"
              className="hover:bg-accent inline-flex size-11 items-center justify-center rounded-md disabled:opacity-40 sm:size-8"
              aria-label={`Trust ${source} more`}
              disabled={disabled || index === 0}
              onClick={() => {
                onChange(moveSourceTrust(ranks, source, -1));
              }}
              data-testid={`trust-up-${source}`}
            >
              <ChevronUp className="size-4" />
            </button>
            <button
              type="button"
              className="hover:bg-accent inline-flex size-11 items-center justify-center rounded-md disabled:opacity-40 sm:size-8"
              aria-label={`Trust ${source} less`}
              disabled={disabled || index === order.length - 1}
              onClick={() => {
                onChange(moveSourceTrust(ranks, source, 1));
              }}
              data-testid={`trust-down-${source}`}
            >
              <ChevronDown className="size-4" />
            </button>
          </li>
        ))}
      </ol>
    </div>
  );
}
