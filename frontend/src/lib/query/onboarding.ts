"use client";

import { useQuery } from "@tanstack/react-query";

import { bffFetch } from "@/lib/api/client";
import type { OnboardingPatch, OnboardingState } from "@/lib/domain/onboarding";
import { queryKeys } from "./keys";

/** `GET /api/me/onboarding`: the reader's first-run state here, and what the
 * workspace is called. */
export interface OnboardingRead {
  onboarding: OnboardingState | null;
  workspace: string;
}

/**
 * The signed-in user's first-run state in this workspace (#1404), read once
 * per landing: the offer decides on it at mount, so it is never refetched on
 * focus, and the writes below keep the cached copy current instead.
 */
export function useOnboarding(org: string, enabled: boolean) {
  return useQuery({
    queryKey: queryKeys.onboarding(org),
    queryFn: () => bffFetch(`/api/me/onboarding?org=${encodeURIComponent(org)}`),
    enabled,
    staleTime: Infinity,
    refetchOnWindowFocus: false,
  });
}

/**
 * Record a change of first-run state, resolving to the row as the server now
 * holds it. A failure resolves to `null` rather than throwing: a tour that
 * cannot save its place is still a tour, and the next landing simply reads
 * whatever did get stored. So is a 404, which is the answer for a membership
 * from before first-run state, where a replay records nothing.
 */
export async function sendOnboarding(patch: OnboardingPatch): Promise<OnboardingState | null> {
  try {
    const { onboarding } = await bffFetch("/api/me/onboarding", {
      method: "PATCH",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(patch),
    });
    return onboarding;
  } catch {
    return null;
  }
}

declare module "@/lib/api/contract" {
  interface BffResponseOverrides {
    r_87a0f877d78ac528: [`/api/me/onboarding`, OnboardingRead];
    r_9fbb5a3c40757920: [`patch /api/me/onboarding`, { onboarding: OnboardingState }];
  }
}
