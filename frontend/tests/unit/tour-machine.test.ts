import { describe, expect, it } from "vitest";

import {
  announcement,
  applyPrepared,
  withSteps,
  applicableSteps,
  back,
  clickTargets,
  currentStep,
  isLast,
  isWaiting,
  jumpTo,
  markDone,
  next,
  nextLabel,
  routeReached,
  skipCurrent,
  startRun,
  stepPosition,
  type TourRun,
} from "@/lib/tour/machine";
import { ENGINE_CHECK_TOUR, tourRegistry } from "@/lib/tour/registry";
import type { TourDefinition } from "@/lib/tour/types";

const TOUR: TourDefinition = {
  id: "t",
  version: 1,
  title: "T",
  steps: [
    { id: "intro", title: "Hello", body: "Intro." },
    {
      id: "click",
      title: "Press it",
      body: "Press the button.",
      anchor: "the-button",
      completion: { kind: "click" },
    },
    { id: "admins", title: "Admins only", body: "Settings.", roles: ["admin"] },
    { id: "end", title: "Bye", body: "Done." },
  ],
};

function stepAt(index: number) {
  const step = TOUR.steps[index];
  if (!step) throw new Error(`no step ${String(index)}`);
  return step;
}

function run(role: "viewer" | "steward" | "admin" | null = "admin", at?: string): TourRun {
  const started = startRun(TOUR, role, at);
  if (!started) throw new Error("no run");
  return started;
}

function moved(result: ReturnType<typeof next>): TourRun {
  expect(result.kind).toBe("run");
  return result.run;
}

describe("applicableSteps", () => {
  it("keeps every ungated step and the gated ones the role passes", () => {
    expect(applicableSteps(TOUR, "admin").map((step) => step.id)).toEqual([
      "intro",
      "click",
      "admins",
      "end",
    ]);
    expect(applicableSteps(TOUR, "viewer").map((step) => step.id)).toEqual([
      "intro",
      "click",
      "end",
    ]);
  });

  it("leaves a gated step out for a reader with no role in the org", () => {
    expect(applicableSteps(TOUR, null).map((step) => step.id)).not.toContain("admins");
  });
});

describe("startRun", () => {
  it("starts at the first step, with nothing done", () => {
    const fresh = run();
    expect(currentStep(fresh).id).toBe("intro");
    expect(fresh.done.size).toBe(0);
    expect(fresh.input).toBe("start");
  });

  it("resumes at last_step when it still applies", () => {
    expect(currentStep(run("admin", "admins")).id).toBe("admins");
  });

  it("starts over when last_step no longer applies or no longer exists", () => {
    expect(currentStep(run("viewer", "admins")).id).toBe("intro");
    expect(currentStep(run("admin", "gone")).id).toBe("intro");
    const fromNull = startRun(TOUR, "admin", null);
    expect(fromNull && currentStep(fromNull).id).toBe("intro");
  });

  it("refuses a tour with no step for this reader", () => {
    const gated: TourDefinition = { ...TOUR, steps: [{ ...stepAt(2) }] };
    expect(startRun(gated, "viewer")).toBeNull();
  });
});

describe("moving", () => {
  it("Next waits on a completion condition, then unlocks", () => {
    const atClick = moved(next(run(), "pointer"));
    expect(currentStep(atClick).id).toBe("click");
    expect(isWaiting(atClick)).toBe(true);
    expect(next(atClick, "pointer")).toEqual({ kind: "run", run: atClick });
    const done = markDone(atClick, "click");
    expect(isWaiting(done)).toBe(false);
    expect(currentStep(moved(next(done, "keyboard"))).id).toBe("admins");
  });

  it("Skip forces past a waiting step", () => {
    const atClick = moved(next(run(), "pointer"));
    expect(currentStep(moved(next(atClick, "pointer", true))).id).toBe("admins");
  });

  it("records how the move was asked for and which way it went", () => {
    const forward = moved(next(run(), "keyboard"));
    expect(forward.input).toBe("keyboard");
    expect(forward.direction).toBe(1);
    const backward = back(forward, "pointer");
    expect(backward.input).toBe("pointer");
    expect(backward.direction).toBe(-1);
    expect(currentStep(backward).id).toBe("intro");
  });

  it("Back on the first step stays put", () => {
    const fresh = run();
    expect(back(fresh, "pointer")).toBe(fresh);
  });

  it("a done step stays done, so going back never locks it again", () => {
    const done = markDone(moved(next(run(), "pointer")), "click");
    const returned = moved(next(back(moved(next(done, "pointer")), "pointer"), "pointer"));
    expect(currentStep(back(returned, "pointer")).id).toBe("click");
    expect(isWaiting(back(returned, "pointer"))).toBe(false);
  });

  it("markDone is a no-op on a step already done", () => {
    const done = markDone(run(), "intro");
    expect(markDone(done, "intro")).toBe(done);
  });

  it("Next past the last step finishes the run", () => {
    const last = run("admin", "end");
    expect(isLast(last)).toBe(true);
    expect(next(last, "pointer").kind).toBe("finished");
  });
});

describe("skipCurrent", () => {
  it("passes over a step in the direction the reader was going", () => {
    const forward = moved(next(run(), "pointer"));
    expect(currentStep(moved(skipCurrent(forward))).id).toBe("admins");
    const backward = back(run("admin", "admins"), "pointer");
    expect(currentStep(moved(skipCurrent(backward))).id).toBe("intro");
  });

  it("finishes the run when the last step is skipped going forward", () => {
    expect(skipCurrent(moved(next(run("admin", "admins"), "pointer"))).kind).toBe("finished");
  });

  it("turns round at the start rather than landing nowhere", () => {
    const atStart = back(run("admin", "click"), "pointer");
    const turned = moved(skipCurrent(atStart));
    expect(currentStep(turned).id).toBe("click");
    expect(turned.direction).toBe(1);
  });

  it("finishes a one-step run whose only step is skipped", () => {
    const single = startRun({ ...TOUR, steps: [stepAt(0)] }, "admin");
    if (!single) throw new Error("no run");
    expect(skipCurrent(single).kind).toBe("finished");
    expect(skipCurrent({ ...single, direction: -1 }).kind).toBe("finished");
  });
});

describe("what the coachmark says", () => {
  it("counts the steps this reader sees", () => {
    expect(stepPosition(run("admin", "end"))).toEqual({ n: 4, of: 4 });
    expect(stepPosition(run("viewer", "end"))).toEqual({ n: 3, of: 3 });
  });

  it("labels Next by whether the step waited and whether it is the last", () => {
    expect(nextLabel(run())).toBe("Next");
    const atClick = moved(next(run(), "pointer"));
    expect(nextLabel(atClick)).toBe("Next");
    expect(nextLabel(markDone(atClick, "click"))).toBe("Done — next");
    expect(nextLabel(run("admin", "end"))).toBe("Finish");
    const lastWaits = startRun({ ...TOUR, steps: [stepAt(1)] }, "admin");
    if (!lastWaits) throw new Error("no run");
    expect(nextLabel(markDone(lastWaits, "click"))).toBe("Done — finish");
  });

  it("announces the step's place and title", () => {
    expect(announcement(run("admin", "click"))).toBe("Step 2 of 4: Press it");
  });

  it("throws rather than invent a step for an index out of range", () => {
    expect(() => currentStep({ ...run(), index: 9 })).toThrow(/no step 9/);
  });
});

describe("clickTargets", () => {
  it("is the step's own anchor, or the one or several the condition names", () => {
    expect(clickTargets(stepAt(1))).toEqual(["the-button"]);
    expect(
      clickTargets({
        id: "x",
        title: "",
        body: "",
        completion: { kind: "click", anchor: "other" },
      }),
    ).toEqual(["other"]);
    expect(
      clickTargets({
        id: "x",
        title: "",
        body: "",
        completion: { kind: "click", anchor: ["create-key", "copy-call"] },
      }),
    ).toEqual(["create-key", "copy-call"]);
  });

  it("is empty for a step that waits on something else, or on nothing", () => {
    expect(clickTargets(stepAt(0))).toEqual([]);
    expect(
      clickTargets({
        id: "x",
        title: "",
        body: "",
        completion: { kind: "route", path: () => "/" },
      }),
    ).toEqual([]);
    expect(clickTargets({ id: "x", title: "", body: "", completion: { kind: "click" } })).toEqual(
      [],
    );
  });
});

describe("routeReached", () => {
  it("matches the path itself and pages under it, not a sibling sharing a prefix", () => {
    expect(routeReached("/acme/default/records", "/acme/default/records")).toBe(true);
    expect(routeReached("/acme/default/records/01abc", "/acme/default/records")).toBe(true);
    expect(routeReached("/acme/default/records", "/acme/default/records/")).toBe(true);
    expect(routeReached("/acme/default/recordsets", "/acme/default/records")).toBe(false);
    expect(routeReached("/acme/default/dashboard", "/acme/default/records")).toBe(false);
  });

  it("with below, matches only a page under the path", () => {
    expect(routeReached("/acme/default/records/01abc", "/acme/default/records", true)).toBe(true);
    expect(routeReached("/acme/default/records", "/acme/default/records", true)).toBe(false);
    expect(routeReached("/acme/default/records/", "/acme/default/records", true)).toBe(false);
  });

  it("ignores the target's query and fragment", () => {
    expect(routeReached("/acme/settings/api-keys", "/acme/settings/api-keys?ds=people")).toBe(true);
    expect(routeReached("/acme/settings/api-keys", "/acme/settings/api-keys#new")).toBe(true);
  });
});

describe("tourRegistry", () => {
  it("offers the engine-check tour only beside the test fixtures", () => {
    expect([...tourRegistry({ fixtures: true }).keys()]).toContain("engine-check");
    expect([...tourRegistry({ fixtures: false }).keys()]).not.toContain("engine-check");
  });

  it("builds the engine-check routes from the context", () => {
    const context = {
      org: "acme",
      ds: "people",
      role: "steward" as const,
      pathname: "/acme/people",
    };
    const [open, search] = ENGINE_CHECK_TOUR.steps;
    expect(open?.completion?.kind === "route" && open.completion.path(context)).toBe(
      "/acme/people/records",
    );
    expect(search?.route?.(context)).toBe("/acme/people/records");
  });
});

describe("a closing card and Skip ahead", () => {
  const WITH_CLOSING: TourDefinition = {
    ...TOUR,
    steps: [...TOUR.steps, { id: "done", title: "All done", body: "x", closing: true }],
  };

  it("does not count the closing card, and announces it by title alone", () => {
    const started = startRun(WITH_CLOSING, "admin", "done");
    if (!started) throw new Error("no run");
    expect(stepPosition(started)).toEqual({ n: 5, of: 4 });
    expect(announcement(started)).toBe("All done");
    const last = startRun(WITH_CLOSING, "admin", "end");
    if (!last) throw new Error("no run");
    expect(stepPosition(last)).toEqual({ n: 4, of: 4 });
  });

  it("jumps forward to the named step, and never backwards or nowhere", () => {
    const atClick = moved(next(run(), "pointer"));
    const jumped = jumpTo(atClick, "end", "pointer");
    expect(currentStep(jumped).id).toBe("end");
    expect(jumped.direction).toBe(1);
    expect(jumpTo(jumped, "intro", "pointer")).toBe(jumped);
    expect(jumpTo(atClick, "no-such-step", "pointer")).toBe(atClick);
  });
});

describe("applyPrepared and withSteps", () => {
  it("leaves a step out on null, and overrides only what was decided", () => {
    const step = stepAt(1);
    expect(applyPrepared(step, null)).toBeNull();
    const decided = applyPrepared(step, { title: "Picked", route: "/acme/x", completion: null });
    expect(decided?.title).toBe("Picked");
    expect(decided?.body).toBe(step.body);
    expect(decided?.completion).toBeUndefined();
    expect(decided?.route?.({ org: "a", ds: "b", role: null, pathname: "/" })).toBe("/acme/x");
    expect(applyPrepared(step, {})?.completion).toEqual(step.completion);
    const waits = applyPrepared(stepAt(0), { completion: { kind: "click", anchor: "x" } });
    expect(waits?.completion).toEqual({ kind: "click", anchor: "x" });
  });

  it("builds the run over what is left, at the step to resume when it is still there", () => {
    const base = run();
    const kept = [stepAt(0), stepAt(3)];
    expect(withSteps(base, kept, "end")?.index).toBe(1);
    expect(withSteps(base, kept, "click")?.index).toBe(0);
    expect(withSteps(base, [], null)).toBeNull();
  });
});
