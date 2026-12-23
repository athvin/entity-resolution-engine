import type { HTMLAttributes, ReactNode } from "react";

import { cn } from "@/lib/utils";

/**
 * The one lit panel on a screen: brand blue on near-black, a frosted card on
 * the left that says the finding in one figure and one sentence, and the
 * evidence for it on the right.
 *
 * It carries the `dark` class, so everything inside resolves to the dark
 * tokens in either theme and no child needs to know where it is. At most one
 * per screen: a second would leave neither of them the thing to look at.
 */
export function FeaturePanel({
  title,
  description,
  figure,
  finding,
  children,
  className,
  ...props
}: Omit<HTMLAttributes<HTMLElement>, "title"> & {
  title: ReactNode;
  description?: ReactNode;
  figure?: ReactNode;
  finding?: ReactNode;
}) {
  return (
    <section
      className={cn(
        "dark feature-panel text-foreground grid gap-3 rounded-3xl border p-3 lg:grid-cols-[17rem_minmax(0,1fr)]",
        className,
      )}
      {...props}
    >
      <div className="feature-panel-card flex flex-col gap-6 rounded-2xl border p-5">
        <div className="flex flex-col gap-1">
          <h2 className="text-lg font-semibold tracking-tight">{title}</h2>
          {description !== undefined && (
            <p className="text-muted-foreground text-sm">{description}</p>
          )}
        </div>
        {(figure !== undefined || finding !== undefined) && (
          <div className="mt-auto flex flex-col gap-3">
            {figure}
            {finding !== undefined && <div className="text-sm">{finding}</div>}
          </div>
        )}
      </div>
      <div className="flex min-w-0 flex-col justify-center p-3 lg:p-6">{children}</div>
    </section>
  );
}

/** A percentage set as a figure: the number large, its sign small and raised. */
export function Percent({ value }: { value: number | string }) {
  return (
    <>
      {value}
      <span className="ml-0.5 align-super text-[0.45em] leading-none">%</span>
    </>
  );
}
