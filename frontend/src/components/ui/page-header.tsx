import type { ReactNode } from "react";

import { cn } from "@/lib/utils";

/**
 * The top of every app screen: what this place is, in one line why you would
 * be here, and the one thing you most likely came to do.
 *
 * It is the marketing site's section heading brought into the app (design doc
 * §3.3): a mono eyebrow in the brand ink, a title at a scale that reads as the
 * screen's name, and a sentence under it. The eyebrow is for a fact about the
 * screen right now ("14 waiting", "draft 8, not published"), not a restatement
 * of the title, and is left out when there is no such fact.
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
  eyebrow,
  title,
  description,
  actions,
  tabs,
  className,
}: {
  eyebrow?: ReactNode;
  title: ReactNode;
  description?: ReactNode;
  actions?: ReactNode;
  tabs?: ReactNode;
  className?: string;
}) {
  return (
    <header className={cn("flex flex-col gap-4", className)} data-testid="page-header">
      <div className="flex flex-wrap items-end justify-between gap-x-6 gap-y-3">
        <div className="flex min-w-0 flex-col gap-1.5">
          {eyebrow !== undefined && (
            <p className="text-brand-ink font-mono text-[11px] font-medium tracking-[0.14em] uppercase">
              {eyebrow}
            </p>
          )}
          <h1 className="text-2xl font-medium tracking-tight text-balance lg:text-3xl">{title}</h1>
          {description !== undefined && (
            <p className="text-muted-foreground max-w-prose text-sm lg:text-base">{description}</p>
          )}
        </div>
        {present(actions) && <div className="flex flex-wrap items-center gap-2">{actions}</div>}
      </div>
      {present(tabs) && tabs}
    </header>
  );
}
