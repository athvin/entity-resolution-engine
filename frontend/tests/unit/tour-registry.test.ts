import { describe, expect, it } from "vitest";

import { TOUR_KINDS, TOUR_VERSIONS, type TourKind } from "@/lib/domain/onboarding";
import { anchorSelector } from "@/lib/tour/anchors";
import { stepPosition, startRun } from "@/lib/tour/machine";
import { ENGINE_CHECK_TOUR, KIND_TOURS, tourForKind, tourRegistry } from "@/lib/tour/registry";
import { FOUNDER_TOUR, SAMPLE_DATASET, tourDataset } from "@/lib/tour/tours/founder";
import { MEMBER_TOUR, nameList } from "@/lib/tour/tours/member";

/**
 * The tours a deployment registers, held to the rules the engine and the
 * stored state rely on (#1404, #1406).
 *
 * The version pin is the one that matters most: a first-run row records the
 * version it was offered, and `TOUR_VERSIONS` decides whether a newer one is
 * offered again. A tour whose own `version` drifted from that number would be
 * stored as one version and offered as another.
 */

describe("the kind tours", () => {
  it("are one per first-run kind, each named after it", () => {
    for (const tour of KIND_TOURS) {
      expect(TOUR_KINDS as readonly string[]).toContain(tour.id);
    }
    expect(new Set(KIND_TOURS.map((tour) => tour.id)).size).toBe(KIND_TOURS.length);
  });

  it("carry exactly the version TOUR_VERSIONS says is current", () => {
    for (const tour of KIND_TOURS) {
      expect(tour.version, tour.id).toBe(TOUR_VERSIONS[tour.id as TourKind]);
    }
  });

  for (const tour of [...KIND_TOURS, ENGINE_CHECK_TOUR]) {
    describe(tour.id, () => {
      it("has unique step ids, all kebab-case", () => {
        const ids = tour.steps.map((step) => step.id);
        expect(new Set(ids).size).toBe(ids.length);
        for (const id of ids) expect(id).toMatch(/^[a-z0-9]+(?:-[a-z0-9]+)*$/);
      });

      it("names only valid anchors", () => {
        for (const step of tour.steps) {
          if (step.anchor) expect(() => anchorSelector(step.anchor ?? "")).not.toThrow();
          const completion = step.completion;
          if (completion?.kind === "click" && completion.anchor !== undefined) {
            const named =
              typeof completion.anchor === "string" ? [completion.anchor] : completion.anchor;
            for (const id of named) expect(() => anchorSelector(id)).not.toThrow();
          }
        }
      });

      it("jumps only forward, to steps that exist", () => {
        tour.steps.forEach((step, index) => {
          if (!step.skipAhead) return;
          const target = tour.steps.findIndex((other) => other.id === step.skipAhead?.to);
          expect(target, step.id).toBeGreaterThan(index);
        });
      });

      it("puts a closing card, if it has one, last", () => {
        const closing = tour.steps.findIndex((step) => step.closing);
        if (closing !== -1) expect(closing).toBe(tour.steps.length - 1);
      });
    });
  }
});

describe("tourForKind", () => {
  it("finds the founder tour everywhere", () => {
    expect(tourForKind("founder", tourRegistry({ fixtures: false }))).toBe("founder");
    expect(tourForKind("founder", tourRegistry({ fixtures: true }))).toBe("founder");
  });

  it("finds the member tour everywhere", () => {
    expect(tourForKind("member", tourRegistry({ fixtures: false }))).toBe("member");
    expect(tourForKind("member", tourRegistry({ fixtures: true }))).toBe("member");
  });

  it("stands the engine-check tour in for a kind with none, only beside the fixtures", () => {
    // Every kind has a tour today, so the fallback is exercised against
    // registries built without one: what a kind added later would meet.
    const fixtures = new Map([[ENGINE_CHECK_TOUR.id, ENGINE_CHECK_TOUR]]);
    expect(tourForKind("member", fixtures)).toBe("engine-check");
    expect(tourForKind("member", new Map())).toBeNull();
  });
});

describe("the founder tour", () => {
  const context = (ds: string, pathname = `/acme/${ds}/dashboard`) => ({
    org: "acme",
    ds,
    role: "admin" as const,
    pathname,
  });

  it("is seven steps and a closing card", () => {
    const run = startRun(FOUNDER_TOUR, "admin");
    if (!run) throw new Error("no run");
    expect(stepPosition(run)).toEqual({ n: 1, of: 7 });
    expect(FOUNDER_TOUR.steps.map((step) => step.id)).toEqual([
      "workspace",
      "create-dataset",
      "add-source",
      "run",
      "review",
      "golden-record",
      "api",
      "done",
    ]);
  });

  it("builds in the reader's dataset, or the suggested one from an org-level page", () => {
    expect(tourDataset(context("people"))).toBe("people");
    expect(tourDataset(context("default"))).toBe(SAMPLE_DATASET);
  });

  it("routes each step to its place", () => {
    const route = (id: string, ds: string, pathname?: string) =>
      FOUNDER_TOUR.steps.find((step) => step.id === id)?.route?.(context(ds, pathname)) ?? null;
    expect(route("create-dataset", "default")).toBe("/acme/datasets/new?sample=1");
    // Step 2's own link brings the reader to the wizard; a resumed reader in
    // their dataset is taken there.
    expect(route("add-source", "default")).toBeNull();
    expect(route("add-source", "meridian-sample")).toBe("/acme/meridian-sample/sources/new");
    // The wizard is already carrying the reader to the run.
    expect(route("run", "meridian-sample", "/acme/meridian-sample/sources/new")).toBeNull();
    expect(route("run", "meridian-sample")).toBe("/acme/meridian-sample/runs");
    expect(route("review", "default")).toBe("/acme/meridian-sample/reviews");
    expect(route("golden-record", "meridian-sample")).toBe("/acme/meridian-sample/records");
    expect(route("api", "meridian-sample")).toBe("/acme/settings/api-keys?ds=meridian-sample");
  });

  it("lets a slow or failed run skip to the API", () => {
    expect(FOUNDER_TOUR.steps.find((step) => step.id === "run")?.skipAhead?.to).toBe("api");
  });
});

describe("the member tour", () => {
  const ids = (role: "viewer" | "steward" | "admin") => {
    const run = startRun(MEMBER_TOUR, role);
    if (!run) throw new Error("no run");
    return run.steps.map((step) => step.id);
  };

  it("shows each role exactly its steps: 1, 2, 3, 5, 7 / 1–5, 7 / all seven", () => {
    expect(ids("viewer")).toEqual([
      "workspace",
      "golden-record",
      "duplicates",
      "runs",
      "who-to-ask",
      "done",
    ]);
    expect(ids("steward")).toEqual([
      "workspace",
      "golden-record",
      "duplicates",
      "review",
      "runs",
      "who-to-ask",
      "done",
    ]);
    expect(ids("admin")).toEqual([
      "workspace",
      "golden-record",
      "duplicates",
      "review",
      "runs",
      "admin-tools",
      "who-to-ask",
      "done",
    ]);
  });

  it("is registered for the member kind", () => {
    expect(tourForKind("member", tourRegistry({ fixtures: false }))).toBe("member");
  });

  it("never waits on a write: no step holds Next for an action", () => {
    for (const step of MEMBER_TOUR.steps) expect(step.completion, step.id).toBeUndefined();
  });

  it("names the admins the way a person would", () => {
    expect(nameList([])).toBe("");
    expect(nameList(["Dana"])).toBe("Dana");
    expect(nameList(["Dana", "Lee"])).toBe("Dana and Lee");
    expect(nameList(["Dana", "Lee", "Sam"])).toBe("Dana, Lee and Sam");
  });
});
