import type { ReactNode } from "react";

import { cn } from "@/lib/utils";

/**
 * The top of every app screen: what this place is, in one line why you would
 * be here, and the one thing you most likely came to do.
 *
 * `fact` sits on the title's own line, in the muted ink: something true of the
 * screen right now ("14 waiting", "draft 8, not published"), not a restatement
 * of the title, and left out when there is no such fact. It is never a small
 * capitals label above the title.
 *
 * `actions` wraps under the text on a narrow screen instead of squeezing it.
 * `tabs` is for a tab strip or filter row that switches what the screen
 * shows: it sits under the title, on the title's side, where the eye already
 * is, and not pushed across the page with the buttons.
 *
 * The header sets no outer margin. Every screen is a flex column with its own
 * gap, and a margin here would add to that gap instead of replacing it.
 *
 * `actions` and `tabs` take a conditional (`cond && <x />`) as written at the
 * call site: `false` and `null` render nothing, not an empty container.
 */
function present(node: ReactNode): boolean {
  return node !== undefined && node !== null && node !== false;
}

export function PageHeader({
  fact,
  title,
  description,
  actions,
  tabs,
  className,
}: {
  fact?: ReactNode;
  title: ReactNode;
  description?: ReactNode;
  actions?: ReactNode;
  tabs?: ReactNode;
  className?: string;
}) {
  return (
    <header className={cn("flex flex-col gap-4", className)} data-testid="page-header">
      <div className="flex flex-wrap items-end justify-between gap-x-6 gap-y-3">
        <div className="flex min-w-0 flex-col gap-1">
          <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
            <h1 className="text-3xl font-normal tracking-tight text-balance lg:text-4xl">
              {title}
            </h1>
            {present(fact) && <p className="text-muted-foreground text-sm">{fact}</p>}
          </div>
          {description !== undefined && (
            <p className="text-muted-foreground max-w-prose text-sm">{description}</p>
          )}
        </div>
        {present(actions) && <div className="flex flex-wrap items-center gap-2">{actions}</div>}
      </div>
      {present(tabs) && tabs}
    </header>
  );
}
