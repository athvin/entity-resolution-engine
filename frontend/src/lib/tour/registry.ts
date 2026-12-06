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

/** The tours this deployment can run, by id. */
export function tourRegistry(options: { fixtures: boolean }): ReadonlyMap<string, TourDefinition> {
  const tours: TourDefinition[] = [];
  if (options.fixtures) tours.push(ENGINE_CHECK_TOUR);
  return new Map(tours.map((tour) => [tour.id, tour]));
}
