import type { ReactNode } from "react";

import { cn } from "@/lib/utils";

/**
 * The tab strip under a page title: a rounded track, and the current tab as
 * the one inverted pill on it. The track scrolls sideways on a narrow screen
 * instead of wrapping, so it stays one control.
 */
export function PillTabs<Id extends string>({
  tabs,
  value,
  onChange,
  label,
  testId,
}: {
  tabs: readonly { id: Id; label: ReactNode }[];
  value: Id;
  onChange: (id: Id) => void;
  label: string;
  testId: (id: Id) => string;
}) {
  return (
    <div
      className="bg-card flex w-fit max-w-full gap-0.5 overflow-x-auto rounded-full border p-1"
      role="tablist"
      aria-label={label}
    >
      {tabs.map((tab) => (
        <button
          key={tab.id}
          type="button"
          role="tab"
          aria-selected={value === tab.id}
          onClick={() => {
            onChange(tab.id);
          }}
          className={cn(
            "focus-visible:ring-ring h-11 shrink-0 rounded-full px-4 text-sm font-medium transition-colors focus-visible:ring-2 focus-visible:outline-none focus-visible:ring-inset lg:h-8",
            value === tab.id
              ? "bg-foreground text-background"
              : "text-muted-foreground hover:bg-accent hover:text-foreground",
          )}
          data-testid={testId(tab.id)}
        >
          {tab.label}
        </button>
      ))}
    </div>
  );
}
