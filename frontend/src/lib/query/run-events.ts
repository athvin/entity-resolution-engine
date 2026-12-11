import { useInfiniteQuery } from "@tanstack/react-query";

import { bffFetch } from "@/lib/api/client";
import { queryKeys } from "./keys";

/** One entity event a run emitted (`RunEventItem`). */
export interface RunEvent {
  id: string;
  seq: number;
  run_id: string;
  entity_id: string;
  event_type: string;
  details: unknown;
  occurred_at: string;
}

/** One keyset page of a run's events (`RunEventPage`). */
export interface RunEventPage {
  items: RunEvent[];
  next_cursor: string | null;
  run_id: string;
  snapshot: number;
}

/** How many events a page holds: enough to read, few enough to render at once. */
const PAGE = 25;

/**
 * What one run changed, a page at a time, optionally of one event type.
 * Only fetched when `enabled`: the card asks for it once the run has
 * finished, never while it is still writing events.
 */
export function useRunEvents(
  org: string,
  ds: string,
  runId: string | null,
  eventType: string | null,
  enabled: boolean,
) {
  return useInfiniteQuery({
    queryKey: [...queryKeys.job(org, ds, runId ?? ""), "entity-events", eventType ?? "all"],
    queryFn: ({ pageParam }) => {
      const params = new URLSearchParams({ limit: String(PAGE) });
      if (pageParam) params.set("cursor", pageParam);
      if (eventType) params.set("event_type", eventType);
      return bffFetch(
        `/api/orgs/${org}/datasets/${ds}/runs/${encodeURIComponent(runId ?? "")}/entity-events?${params.toString()}`,
      );
    },
    initialPageParam: "",
    getNextPageParam: (last) => last.next_cursor ?? undefined,
    enabled: enabled && runId !== null,
  });
}

declare module "@/lib/api/contract" {
  interface BffResponseOverrides {
    r_5231e997d3807091: [
      `/api/orgs/${string}/datasets/${string}/runs/${string}/entity-events`,
      RunEventPage,
    ];
  }
}
