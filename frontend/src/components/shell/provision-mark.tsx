"use client";

import { CheckCircle2 } from "lucide-react";

import { Working } from "@/components/ui/working";
import { useObservedChange } from "@/lib/use-motion";
import { cn } from "@/lib/utils";

/**
 * Whether a provisioning flip to `active` was watched (#1352).
 *
 * The first value counts as the starting point, never as a change. Both
 * callers render only after their create call has returned, so they start
 * from the state that call reported (`provisioning`), not from nothing.
 * `undefined` still means "not known yet" for anyone who has no such answer,
 * and a hidden tab does not count either (motion.md, "Seen while watching").
 */
export function useProvisionWatched(state: string | undefined): boolean {
  const seen = useObservedChange(state === undefined ? undefined : state === "active");
  return seen > 0 && state === "active";
}

/**
 * The end of a provisioning card's title: the house dots while it is being
 * provisioned, then a check. The check marks in only when the flip was
 * watched; otherwise it is simply there. Provisioning is rare, which is what
 * earns it a receipt at all.
 */
export function ProvisionMark({ state, watched }: { state: string; watched: boolean }) {
  if (state === "provisioning") return <Working className="text-muted-foreground" />;
  if (state !== "active") return null;
  return (
    <CheckCircle2
      aria-hidden="true"
      className={cn("size-4", watched && "motion-safe:animate-mark-in")}
      data-testid="provision-finished"
      data-watched={watched ? "true" : "false"}
    />
  );
}
