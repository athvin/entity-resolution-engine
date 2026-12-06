"use client";

import Link from "next/link";
import { usePathname } from "next/navigation";

import { NAV_GROUPS, NAV_ITEMS } from "@/lib/nav";
import { useMetrics } from "@/lib/query/hooks";
import { useDatasetSlug } from "@/lib/use-dataset-slug";
import { cn } from "@/lib/utils";

/** Desktop navigation: a left rail grouped by job (hidden below lg). */
export function NavRail({ org }: { org: string }) {
  const pathname = usePathname();
  const ds = useDatasetSlug();
  // The same query the dashboard reads, so the two can never disagree about
  // how many close calls are waiting. Undefined until it lands and on a
  // dataset that cannot answer yet: no badge is drawn then, never a zero.
  const openReviews = useMetrics(org, ds).data?.open_reviews;
  return (
    <nav
      aria-label="Primary"
      className="sticky top-14 hidden h-[calc(100dvh-3.5rem)] w-52 shrink-0 flex-col gap-4 overflow-y-auto border-r p-3 lg:flex"
      data-testid="nav-rail"
    >
      {NAV_GROUPS.map((group) => (
        <div
          key={group.id}
          role="group"
          aria-labelledby={`nav-group-${group.id}`}
          className="flex flex-col gap-0.5"
        >
          <span
            id={`nav-group-${group.id}`}
            className="text-muted-foreground px-3 pb-1 font-mono text-[11px] font-medium tracking-[0.14em] uppercase"
          >
            {group.label}
          </span>
          {NAV_ITEMS.filter((item) => item.group === group.id).map((item) => {
            const href = item.path(org, ds);
            const active = pathname.startsWith(href);
            if (!item.enabled) {
              return (
                <span
                  key={item.id}
                  aria-disabled="true"
                  title={`Coming in ${item.milestone ?? "a later milestone"}`}
                  className="text-muted-foreground flex cursor-not-allowed items-center gap-3 rounded-md px-3 py-2 text-sm"
                >
                  <item.icon className="size-4" />
                  {item.label}
                  <span className="ml-auto text-[10px] font-medium tracking-wide uppercase">
                    soon
                  </span>
                </span>
              );
            }
            return (
              <Link
                key={item.id}
                href={href}
                aria-current={active ? "page" : undefined}
                data-tour={`nav-${item.id}`}
                className={cn(
                  "hover:bg-accent hover:text-accent-foreground flex items-center gap-3 rounded-md px-3 py-2 text-sm font-medium transition-colors",
                  // Where you are is the brand's job: its ground behind the
                  // row and its ink on the icon. The label stays in the
                  // foreground colour and keeps its weight.
                  active ? "bg-brand-subtle text-foreground" : "text-muted-foreground",
                )}
              >
                <item.icon className={cn("size-4", active && "text-brand-ink")} />
                {item.label}
                {item.id === "reviews" && openReviews !== undefined && openReviews > 0 && (
                  <span
                    data-testid="nav-review-count"
                    className="bg-caution-subtle text-caution ml-auto rounded-full px-2 text-xs font-medium tabular-nums"
                  >
                    {openReviews}
                    <span className="sr-only"> waiting</span>
                  </span>
                )}
              </Link>
            );
          })}
        </div>
      ))}
    </nav>
  );
}
