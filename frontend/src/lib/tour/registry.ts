import type { TourKind } from "@/lib/domain/onboarding";
import { FOUNDER_TOUR } from "./tours/founder";
import { MEMBER_TOUR } from "./tours/member";
import type { TourDefinition } from "./types";

/**
 * The throwaway two-step tour the engine is built and tested against (#1405).
 *
 * It exercises the parts the real tours lean on: a step whose Next waits for
 * the reader to open a page through the very control the spotlight is on, and
 * a step that lives on another route and waits there for its anchor. It
 * exists only where the test fixtures do (`ERWEB_TEST_FIXTURES=1`), so no
 * deployment can offer it. The founder (#1406) and member (#1407) tours
 * replace it as the engine's real users.
 */
export const ENGINE_CHECK_TOUR: TourDefinition = {
  id: "engine-check",
  version: 1,
  title: "Engine check",
  steps: [
    {
      id: "open-records",
      title: "Records live here",
      body: "Every record you send lands in Records, beside the entity it resolved to.",
      anchor: "nav-records",
      completion: {
        kind: "route",
        path: ({ org, ds }) => `/${org}/${ds}/records`,
      },
      waiting: "Open Records to carry on.",
    },
    {
      id: "search-records",
      title: "Find a record",
      body: "Search here to find a record and the entity it belongs to.",
      anchor: "records-search",
      route: ({ org, ds }) => `/${org}/${ds}/records`,
    },
  ],
};

/** The tours every deployment can run, keyed by the first-run kind they
 * serve (`tourForKind` looks them up by that id). */
export const KIND_TOURS: readonly TourDefinition[] = [FOUNDER_TOUR, MEMBER_TOUR];

/** The tours this deployment can run, by id. */
export function tourRegistry(options: { fixtures: boolean }): ReadonlyMap<string, TourDefinition> {
  const tours: TourDefinition[] = [...KIND_TOURS];
  if (options.fixtures) tours.push(ENGINE_CHECK_TOUR);
  return new Map(tours.map((tour) => [tour.id, tour]));
}

/**
 * Which registered tour a kind of first-run offers (#1404), or `null` while
 * there is none, in which case nothing is offered for that kind at all.
 *
 * The founder tour (#1406) registers as `founder` and the member tour (#1407)
 * as `member`. The engine-check fallback is kept for a kind added later with
 * no tour yet: beside the test fixtures it stands in, and elsewhere such a
 * kind offers nothing.
 */
export function tourForKind(
  kind: TourKind,
  tours: ReadonlyMap<string, TourDefinition>,
): string | null {
  for (const id of [kind, ENGINE_CHECK_TOUR.id]) {
    if (tours.has(id)) return id;
  }
  return null;
}
