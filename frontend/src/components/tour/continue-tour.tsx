"use client";

import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { resumesAt } from "@/lib/domain/onboarding";
import { useOnboarding } from "@/lib/query/onboarding";
import { useTour } from "./tour-provider";

/**
 * The founder tour's place on an empty dashboard (#1406).
 *
 * While a founder's tour is unfinished (offered and neither completed nor
 * skipped), the empty-dataset checklist would be a second, competing set of
 * instructions, so this card stands where it stands. Once the tour completes
 * or is dismissed, `useFounderTourUnfinished` answers false and the checklist
 * returns as it was.
 *
 * Inert where tours are off (no engine) and for anyone who is not a founder
 * here, including an impersonating operator, whose read is always empty.
 */
export function useFounderTourUnfinished(org: string): boolean {
  const tour = useTour();
  const read = useOnboarding(org, tour !== null);
  const state = read.data?.onboarding;
  if (!tour || !state || state.kind !== "founder") return false;
  return state.completedAt === null && state.dismissedAt === null;
}

export function ContinueTourCard({ org }: { org: string }) {
  const tour = useTour();
  const read = useOnboarding(org, tour !== null);
  const state = read.data?.onboarding;
  if (!tour || !state) return null;
  const at = resumesAt(state);
  const running = tour.active?.tourId === "founder";
  return (
    <Card className="border-primary/40" data-testid="continue-tour">
      <CardHeader className="p-4 pb-1 lg:p-6 lg:pb-2">
        <CardTitle className="text-base">Continue the tour</CardTitle>
      </CardHeader>
      <CardContent className="flex flex-col items-start gap-3 p-4 pt-2 text-sm lg:p-6 lg:pt-2">
        <p className="text-muted-foreground">
          {running
            ? "The tour is open: follow its card to the next step."
            : at
              ? "You stopped part-way through building it with the Meridian sample. Pick up at the step you left."
              : "Build the whole loop once with the Meridian sample: a dataset, a run, a decision, and a first API call."}
        </p>
        {!running && (
          <Button
            data-testid="continue-tour-start"
            onClick={() => {
              tour.start("founder", { at });
            }}
          >
            {at ? "Continue the tour" : "Start the tour"}
          </Button>
        )}
      </CardContent>
    </Card>
  );
}
