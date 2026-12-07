import { beforeEach, describe, expect, it, vi } from "vitest";

import { applyPrepared, startRun } from "@/lib/tour/machine";
import type { TourContext, TourStep } from "@/lib/tour/types";

/**
 * The member tour's looks at the workspace (#1407), against a workspace
 * served from a table of GET answers. Every request is recorded, so the
 * read-only contract is checked here too.
 */

const answers = new Map<string, unknown>();
const requests: { url: string; method: string }[] = [];

vi.mock("@/lib/api/client", () => ({
  bffFetch: (url: string, init: RequestInit = {}) => {
    requests.push({ url, method: init.method ?? "GET" });
    const path = url.split("?")[0] ?? url;
    const exact = answers.get(url) ?? answers.get(path);
    if (exact === undefined) return Promise.reject(new Error(`no answer for ${url}`));
    return Promise.resolve(exact);
  },
}));

const { MEMBER_TOUR, largestGroup, memberDataset } = await import("@/lib/tour/tours/member");

const context = (ds = "default"): TourContext => ({
  org: "acme",
  ds,
  role: "admin",
  pathname: `/acme/${ds}/dashboard`,
});

/** The steps an admin would walk, prepared as the engine prepares them. */
async function prepared(ds = "default"): Promise<TourStep[]> {
  const run = startRun(MEMBER_TOUR, "admin");
  if (!run) throw new Error("no run");
  const signal = new AbortController().signal;
  const decided = await Promise.all(
    run.steps.map((step) =>
      step.prepare
        ? step.prepare(context(ds), signal).catch(() => null)
        : Promise.resolve(undefined),
    ),
  );
  return run.steps.flatMap((step, index) => {
    const result = decided[index];
    if (result === undefined) return [step];
    const applied = applyPrepared(step, result);
    return applied ? [applied] : [];
  });
}

function workspaceWithData() {
  answers.set("/api/me/onboarding", { onboarding: null, workspace: "Acme" });
  answers.set("/api/orgs/acme/datasets", [
    { name: "default", state: "active" },
    { name: "accounts", state: "active" },
  ]);
  answers.set("/api/orgs/acme/datasets/default/duplicates?min_members=2&limit=1", {
    items: [{ entity_id: "E-1", member_count: 3, members: [] }],
    snapshot: 1,
    next_cursor: null,
  });
  answers.set("/api/orgs/acme/datasets/default/duplicates?limit=200", {
    items: [
      { entity_id: "E-1", member_count: 3, members: ["crm:1"] },
      { entity_id: "E-2", member_count: 5, members: ["crm:2", "web:7"] },
    ],
    snapshot: 1,
    next_cursor: null,
  });
  answers.set("/api/orgs/acme/datasets/default/reviews?status=open&limit=1", {
    items: [{ id: "r1" }],
    next_cursor: null,
  });
  answers.set("/api/orgs/acme/datasets/default/runs", [
    { id: "run-1", mode: "full", status: "succeeded", auto_merged_pairs: 12 },
  ]);
  answers.set("/api/orgs/acme/members", {
    members: [
      { display_name: "Dana", role: "admin" },
      { display_name: "Lee", role: "admin" },
      { display_name: "Sam", role: "viewer" },
    ],
    invites: [{ email: "pending@acme.dev" }],
  });
}

beforeEach(() => {
  answers.clear();
  requests.length = 0;
});

describe("the member tour, prepared", () => {
  it("points every step at the workspace's own data, naming it and its admins", async () => {
    workspaceWithData();
    const steps = await prepared();
    expect(steps.map((step) => step.id)).toEqual([
      "workspace",
      "golden-record",
      "duplicates",
      "review",
      "runs",
      "admin-tools",
      "who-to-ask",
      "done",
    ]);
    const byId = new Map(steps.map((step) => [step.id, step]));
    expect(byId.get("workspace")?.title).toBe("This is Acme's workspace");
    const golden = byId.get("golden-record");
    expect(golden?.route?.(context())).toBe("/acme/default/records/E-1");
    expect(golden?.body).toContain("3 source records");
    const groups = byId.get("duplicates");
    expect(groups?.route?.(context())).toBe("/acme/default/duplicates?member=crm%3A2");
    expect(groups?.body).toContain("largest group: 5 records");
    expect(byId.get("review")?.anchor).toBe("review-decision");
    expect(byId.get("runs")?.body).toContain("merged 12 pairs on its own");
    expect(byId.get("who-to-ask")?.body).toContain("Dana and Lee are the admins here");
    // Never the pending invites' addresses.
    expect(steps.map((step) => step.body).join(" ")).not.toContain("pending@acme.dev");
  });

  it("sends only GET requests", async () => {
    workspaceWithData();
    await prepared();
    expect(requests.length).toBeGreaterThan(0);
    expect(requests.filter((request) => request.method !== "GET")).toEqual([]);
  });

  it("reads the datasets once for the whole tour", async () => {
    workspaceWithData();
    await prepared();
    expect(requests.filter((request) => request.url === "/api/orgs/acme/datasets")).toHaveLength(1);
  });

  it("shows the empty queue in its own words, and leaves out runs when there are none", async () => {
    workspaceWithData();
    answers.set("/api/orgs/acme/datasets/default/reviews?status=open&limit=1", {
      items: [],
      next_cursor: null,
    });
    answers.set("/api/orgs/acme/datasets/default/runs", []);
    const steps = await prepared();
    const review = steps.find((step) => step.id === "review");
    expect(review?.anchor).toBe("review-queue");
    expect(review?.body).toContain("When pairs need a human, they'll appear here");
    expect(steps.map((step) => step.id)).not.toContain("runs");
  });

  it("is three steps in a workspace with no datasets: the workspace, who to ask, done", async () => {
    workspaceWithData();
    answers.set("/api/orgs/acme/datasets", [{ name: "old", state: "purging" }]);
    const steps = await prepared();
    expect(steps.map((step) => step.id)).toEqual(["workspace", "who-to-ask", "done"]);
    expect(steps[0]?.body).toContain("no datasets yet");
  });

  it("leaves out the record step when no record has more than one source", async () => {
    workspaceWithData();
    answers.set("/api/orgs/acme/datasets/default/duplicates?min_members=2&limit=1", {
      items: [],
      snapshot: 1,
      next_cursor: null,
    });
    answers.set("/api/orgs/acme/datasets/default/duplicates?limit=200", {
      items: [],
      snapshot: 1,
      next_cursor: null,
    });
    const ids = (await prepared()).map((step) => step.id);
    expect(ids).not.toContain("golden-record");
    expect(ids).not.toContain("duplicates");
  });
});

describe("largestGroup", () => {
  it("asks for a bigger group past the first page until none comes back", async () => {
    workspaceWithData();
    answers.set("/api/orgs/acme/datasets/default/duplicates?limit=200", {
      items: [{ entity_id: "E-1", member_count: 3, members: ["crm:1"] }],
      snapshot: 1,
      next_cursor: "more",
    });
    answers.set("/api/orgs/acme/datasets/default/duplicates?min_members=4&limit=1", {
      items: [{ entity_id: "E-9", member_count: 9, members: ["crm:9"] }],
      snapshot: 1,
      next_cursor: "more",
    });
    answers.set("/api/orgs/acme/datasets/default/duplicates?min_members=10&limit=1", {
      items: [],
      snapshot: 1,
      next_cursor: null,
    });
    const group = await largestGroup(context(), "default", new AbortController().signal);
    expect(group?.entity_id).toBe("E-9");
    expect(requests.map((request) => request.url)).toEqual([
      "/api/orgs/acme/datasets/default/duplicates?limit=200",
      "/api/orgs/acme/datasets/default/duplicates?min_members=4&limit=1",
      "/api/orgs/acme/datasets/default/duplicates?min_members=10&limit=1",
    ]);
  });

  it("stops after a bounded number of reads", async () => {
    let size = 2;
    answers.set("/api/orgs/acme/datasets/default/duplicates?limit=200", {
      items: [{ entity_id: "E-2", member_count: 2, members: ["crm:2"] }],
      snapshot: 1,
      next_cursor: "more",
    });
    for (let i = 3; i < 40; i += 1) {
      answers.set(`/api/orgs/acme/datasets/default/duplicates?min_members=${String(i)}&limit=1`, {
        items: [{ entity_id: `E-${String(i)}`, member_count: i, members: [`crm:${String(i)}`] }],
        snapshot: 1,
        next_cursor: "more",
      });
      size = i;
    }
    const group = await largestGroup(context(), "default", new AbortController().signal);
    expect(requests).toHaveLength(9);
    expect(group?.member_count).toBeLessThan(size);
  });
});

describe("memberDataset", () => {
  it("is the reader's dataset when the workspace has it, else its first", async () => {
    workspaceWithData();
    const signal = new AbortController().signal;
    expect(await memberDataset(context("accounts"), signal)).toBe("accounts");
    expect(await memberDataset(context("missing"), new AbortController().signal)).toBe("default");
  });
});
