import { bffFetch } from "@/lib/api/client";
import { TOUR_VERSIONS } from "@/lib/domain/onboarding";
import type { JobRow, Metrics } from "@/lib/query/hooks";
import type { ReviewPage } from "@/lib/query/reviews";
import type { TourContext, TourDefinition } from "../types";
import { SAMPLE_DATASET } from "@/lib/domain/sample-dataset";

/**
 * The founder tour, "build it" (#1406): someone who has just founded a
 * workspace does the whole loop once, on the Meridian sample, in the real
 * product: a dataset, a source, a run, a decision, a golden record, and the API
 * answering with their own key.
 *
 * Each step waits on the real thing having happened, read back from the BFF
 * (a dataset exists, a delivery was accepted, a run finished, a decision was
 * saved), never on a click alone where the server can say.
 */

/** What step 2 suggests the sample's dataset be called. */
export { SAMPLE_DATASET };

/**
 * The dataset the tour is building in: the one the reader is in, or, from an
 * org-level page (where the URL names none), the suggested sample dataset.
 */
export function tourDataset(context: TourContext): string {
  return context.ds === "default" ? SAMPLE_DATASET : context.ds;
}

const base = (context: TourContext) => `/api/orgs/${context.org}/datasets/${tourDataset(context)}`;

/**
 * Whether a review decision is saved in the tour's dataset. A decision is
 * staged first (it waits for an apply job, and the review stays `open` until
 * then), so a staged action counts; so does a review already applied, under
 * the statuses the engine applies (`resolved_match`, `resolved_no_match`,
 * `dismissed`).
 */
async function decisionSaved(context: TourContext, signal: AbortSignal): Promise<boolean> {
  const staged = await bffFetch<{ pending_count: number }>(`${base(context)}/staged`, { signal });
  if (staged.pending_count > 0) return true;
  for (const status of ["resolved_match", "resolved_no_match", "dismissed"]) {
    const page = await bffFetch<ReviewPage>(`${base(context)}/reviews?status=${status}&limit=1`, {
      signal,
    });
    if (page.items.length > 0) return true;
  }
  return false;
}

/** The sample's run: the newest delivery run in the tour's dataset. */
async function sampleRun(context: TourContext, signal?: AbortSignal): Promise<JobRow | null> {
  const jobs = await bffFetch<JobRow[]>(`${base(context)}/jobs?limit=20`, signal ? { signal } : {});
  return jobs.find((job) => job.kind === "run_all_incremental") ?? null;
}

export const FOUNDER_TOUR: TourDefinition = {
  id: "founder",
  version: TOUR_VERSIONS.founder,
  title: "Build it",
  steps: [
    {
      id: "workspace",
      title: "This is your workspace",
      body: "Everything lives in a dataset: its own records, rules and results. Switch between them here.",
      anchor: "dataset-switcher",
    },
    {
      id: "create-dataset",
      title: "Create a dataset",
      body: "Call it Meridian sample, keep the kind of records you chose at signup, and create it. Then choose Add a source.",
      anchor: "new-dataset",
      route: (context) => `/${context.org}/datasets/new?sample=1`,
      completion: {
        kind: "click",
        anchor: "add-first-source",
      },
      // Add a source takes the reader into the new dataset's source wizard,
      // which is where step 3 already is.
      advance: "auto",
      waiting: "Create the dataset, then choose Add a source.",
    },
    {
      id: "add-source",
      title: "Add the sample as a source",
      body: "Choose Use our sample file, then check each step: the mappings come suggested, and you confirm them.",
      anchor: "source-wizard",
      // Reached from step 2's link, whose dataset this step cannot know; a
      // reader resuming inside their dataset is taken to its wizard.
      route: (context) =>
        context.ds === "default" ? null : `/${context.org}/${context.ds}/sources/new`,
      completion: {
        kind: "server",
        check: async (context, signal) => (await sampleRun(context, signal)) !== null,
      },
      // Accepting the upload takes the reader to the sample's run.
      advance: "auto",
      waiting: "Finish the wizard to send the sample in.",
    },
    {
      id: "run",
      title: "Watch it resolve",
      body: "Publishing queued training and a full resolution, and the sample's own run follows them. This is that run, as it happens.",
      anchor: "run-status",
      // The source wizard is already taking the reader to the run; from
      // anywhere else, the dataset's runs.
      route: (context) =>
        context.pathname.includes("/sources")
          ? null
          : `/${context.org}/${tourDataset(context)}/runs`,
      completion: {
        kind: "server",
        check: async (context, signal) => (await sampleRun(context, signal))?.state === "succeeded",
      },
      waiting: "Next unlocks when this run finishes.",
      skipAhead: { to: "api", label: "Skip ahead to the API" },
    },
    {
      id: "review",
      title: "Decide a close call",
      body: "These two records might be one. Read the evidence and decide: the same, not the same, or not sure.",
      anchor: "review-decision",
      route: (context) => `/${context.org}/${tourDataset(context)}/reviews`,
      completion: { kind: "server", check: decisionSaved },
      waiting: "Decide this pair to carry on.",
      // A run with no close calls has nothing to decide.
      skipIf: async (context) =>
        (await bffFetch<ReviewPage>(`${base(context)}/reviews?status=open&limit=1`)).items
          .length === 0,
    },
    {
      id: "golden-record",
      title: "Read a golden record",
      body: "Open Meridian Supply's record. Its lineage shows which source records became it, and why each value won.",
      anchor: "golden-record",
      route: (context) => `/${context.org}/${tourDataset(context)}/records`,
      completion: {
        kind: "route",
        path: (context) => `/${context.org}/${tourDataset(context)}/records`,
        below: true,
      },
      waiting: "Open a record to carry on.",
      skipIf: async (context) =>
        (await bffFetch<Metrics>(`${base(context)}/metrics`)).entities === 0,
    },
    {
      id: "api",
      title: "Call the API",
      body: "Create a key, then copy the first call: it reads this dataset back with your key. The key is shown once, so store it now.",
      anchor: "api-first-call",
      route: (context) => `/${context.org}/settings/api-keys?ds=${tourDataset(context)}`,
      completion: {
        kind: "click",
        anchor: ["api-key-create", "api-first-call-copy"],
      },
      waiting: "Create a key or copy the call to carry on.",
    },
    {
      id: "done",
      title: "You've done the whole loop",
      body: "Records in, duplicates resolved, a decision made, a golden record traced, and the API answering with your own key. Start this tour again any time from Help.",
      closing: true,
    },
  ],
};
