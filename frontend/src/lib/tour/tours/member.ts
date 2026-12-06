import { bffFetch } from "@/lib/api/client";
import { TOUR_VERSIONS } from "@/lib/domain/onboarding";
import { rolesAtLeast } from "@/lib/domain/roles";
import type { DatasetSummary } from "@/lib/query/datasets";
import type { DuplicateGroup, DuplicatesPage } from "@/lib/query/duplicates";
import type { RunRow } from "@/lib/query/hooks";
import type { MemberRow } from "@/lib/query/members";
import type { ReviewPage } from "@/lib/query/reviews";
import type { TourContext, TourDefinition } from "../types";

/**
 * The member tour, "find your way" (#1407): someone who has just joined a
 * workspace is shown its real data, not asked to build anything. Each step is
 * prepared from the workspace when the tour starts: it points at a real
 * example, names real people, and is left out when its screen would be empty.
 *
 * **Read-only.** Every request this tour makes is a GET. It decides nothing,
 * edits nothing and creates nothing; the one place a steward may act, the
 * review queue, is theirs to use or to step past.
 */

/** The workspace's datasets, read once per tour start (every step's prepare
 * shares the one read) and without those being deleted. */
const datasetReads = new WeakMap<AbortSignal, Promise<DatasetSummary[]>>();

function datasets(context: TourContext, signal: AbortSignal): Promise<DatasetSummary[]> {
  let read = datasetReads.get(signal);
  if (!read) {
    read = bffFetch<DatasetSummary[]>(`/api/orgs/${context.org}/datasets`, { signal }).then((all) =>
      all.filter((dataset) => dataset.state !== "purging"),
    );
    datasetReads.set(signal, read);
  }
  return read;
}

/**
 * The dataset the tour shows: the one the reader is in, else the first the
 * workspace has. `null` when it has none, which leaves every dataset step out.
 */
export async function memberDataset(
  context: TourContext,
  signal: AbortSignal,
): Promise<string | null> {
  const all = await datasets(context, signal);
  if (all.some((dataset) => dataset.name === context.ds)) return context.ds;
  return all[0]?.name ?? null;
}

/** How many "is there a bigger one?" reads `largestGroup` makes at most. */
const LARGEST_PROBES = 8;

/**
 * The workspace's largest duplicate group. The read has no size order (it
 * pages by entity id), so: the biggest of one page, then "at least one member
 * more than that" until nothing comes back. Every answer is strictly bigger
 * than the last, so this ends in a read or two; the cap only bounds a
 * pathological spread of sizes. `null` when there are no groups.
 */
export async function largestGroup(
  context: TourContext,
  ds: string,
  signal: AbortSignal,
): Promise<DuplicateGroup | null> {
  const base = `/api/orgs/${context.org}/datasets/${ds}/duplicates`;
  const page = await bffFetch<DuplicatesPage>(`${base}?limit=200`, { signal });
  let largest = page.items.reduce<DuplicateGroup | null>(
    (best, group) => (best === null || group.member_count > best.member_count ? group : best),
    null,
  );
  if (largest === null || page.next_cursor === null) return largest;
  for (let probe = 0; probe < LARGEST_PROBES; probe += 1) {
    const bigger: DuplicatesPage = await bffFetch<DuplicatesPage>(
      `${base}?min_members=${String(largest.member_count + 1)}&limit=1`,
      { signal },
    );
    const next = bigger.items[0];
    if (!next) break;
    largest = next;
  }
  return largest;
}

/** "Dana", "Dana and Lee", "Dana, Lee and Sam". */
export function nameList(names: readonly string[]): string {
  if (names.length <= 1) return names[0] ?? "";
  return `${names.slice(0, -1).join(", ")} and ${names[names.length - 1] ?? ""}`;
}

export const MEMBER_TOUR: TourDefinition = {
  id: "member",
  version: TOUR_VERSIONS.member,
  title: "Find your way",
  steps: [
    {
      id: "workspace",
      title: "This is your new workspace",
      body: "Everything here lives in a dataset: its own records, rules and results. Switch between them here.",
      anchor: "dataset-switcher",
      prepare: async (context, signal) => {
        const read = await bffFetch<{ workspace: string }>(
          `/api/me/onboarding?org=${encodeURIComponent(context.org)}`,
          { signal },
        );
        const any = (await datasets(context, signal)).length > 0;
        return {
          title: `This is ${read.workspace}'s workspace`,
          ...(any
            ? {}
            : {
                body: "It has no datasets yet. When an admin creates one, its records, groups and runs appear here.",
              }),
        };
      },
    },
    {
      id: "golden-record",
      title: "A golden record",
      body: "One record per real-world entity, built from every source record that matched. Its lineage shows which records those were, and why each value won.",
      anchor: "golden-record",
      prepare: async (context, signal) => {
        const ds = await memberDataset(context, signal);
        if (!ds) return null;
        const page = await bffFetch<DuplicatesPage>(
          `/api/orgs/${context.org}/datasets/${ds}/duplicates?min_members=2&limit=1`,
          { signal },
        );
        const group = page.items[0];
        if (!group) return null;
        return {
          route: `/${context.org}/${ds}/records/${group.entity_id}`,
          body: `This golden record was built from ${String(group.member_count)} source records. Its lineage shows which ones, and why each value won.`,
        };
      },
    },
    {
      id: "duplicates",
      title: "How duplicates were found",
      body: "A group is the records that resolved to one entity. Its card says which fields matched and how sure the match was.",
      anchor: "duplicate-group",
      prepare: async (context, signal) => {
        const ds = await memberDataset(context, signal);
        if (!ds) return null;
        const group = await largestGroup(context, ds, signal);
        const key = group?.members[0];
        if (!group || !key) return null;
        return {
          // Filtered to that one group, through the filter bar's own member
          // filter, so the reader can clear it and see the rest.
          route: `/${context.org}/${ds}/duplicates?member=${encodeURIComponent(key)}`,
          body: `This workspace's largest group: ${String(group.member_count)} records that resolved to one entity. Its card says which fields matched and how sure the match was.`,
        };
      },
    },
    {
      id: "review",
      title: "The review queue",
      body: "Pairs the matcher was not sure about wait here for a person. Read the evidence and decide, or leave it for now: the tour never decides for you.",
      anchor: "review-decision",
      roles: rolesAtLeast("steward"),
      prepare: async (context, signal) => {
        const ds = await memberDataset(context, signal);
        if (!ds) return null;
        const open = await bffFetch<ReviewPage>(
          `/api/orgs/${context.org}/datasets/${ds}/reviews?status=open&limit=1`,
          { signal },
        );
        const route = `/${context.org}/${ds}/reviews`;
        return open.items.length > 0
          ? { route }
          : {
              route,
              anchor: "review-queue",
              body: "When pairs need a human, they'll appear here. There are none right now.",
            };
      },
    },
    {
      id: "runs",
      title: "The latest run",
      body: "Every resolution is a run. The newest is first, with what it merged on its own; its page lists what it changed.",
      anchor: "latest-run",
      prepare: async (context, signal) => {
        const ds = await memberDataset(context, signal);
        if (!ds) return null;
        const runs = await bffFetch<RunRow[]>(`/api/orgs/${context.org}/datasets/${ds}/runs`, {
          signal,
        });
        const latest = runs[0];
        if (!latest) return null;
        const merged = latest.auto_merged_pairs;
        return {
          route: `/${context.org}/${ds}/runs`,
          ...(typeof merged === "number"
            ? {
                body: `Every resolution is a run. The newest is first: it merged ${String(merged)} pair${merged === 1 ? "" : "s"} on its own, and its page lists what it changed.`,
              }
            : {}),
        };
      },
    },
    {
      id: "admin-tools",
      title: "Where the workspace is run from",
      body: "Members is where you invite a colleague. API keys and each dataset's configuration are here too. The tour only points; it changes nothing.",
      anchor: "settings-nav",
      roles: ["admin"],
      route: (context) => `/${context.org}/settings/members`,
      prepare: async (context, signal) =>
        (await datasets(context, signal)).length === 0 ? null : {},
    },
    {
      id: "who-to-ask",
      title: "Who to ask",
      body: "The workspace's admins manage who can do what here.",
      anchor: "members-table",
      route: (context) => `/${context.org}/settings/members`,
      prepare: async (context, signal) => {
        const read = await bffFetch<{ members: MemberRow[] }>(`/api/orgs/${context.org}/members`, {
          signal,
        });
        const admins = read.members
          .filter((member) => member.role === "admin")
          .map((member) => member.display_name);
        if (admins.length === 0) return {};
        const one = admins.length === 1;
        return {
          body: `${nameList(admins)} ${one ? "is the admin" : "are the admins"} here: ask ${one ? "them" : "one of them"} for access, a new dataset, or anything about how this workspace is set up.`,
        };
      },
    },
    {
      id: "done",
      title: "That's the lay of the land",
      body: "The records, how they were grouped, the runs, and who runs the workspace. Start this tour again any time from Help.",
      closing: true,
    },
  ],
};
