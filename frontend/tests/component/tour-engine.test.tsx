import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { useEffect, useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { TourProvider, useTour, type TourApi } from "@/components/tour/tour-provider";
import type { TourContext, TourDefinition, TourProgress } from "@/lib/tour/types";

/**
 * The tour engine against a page it does not own (#1405): a spotlight on a
 * real control, Next that waits for the reader to use it, a step that changes
 * route and waits there for its anchor, the "not on screen" fallback, Exit and
 * resume, and repositioning on resize.
 *
 * jsdom lays nothing out, so geometry is declared: an element's
 * `data-rect="top,left,width,height"` is its bounding box, and an element is
 * rendered unless it sits under `[hidden]`. The URL is a small store the
 * mocked router writes, so a push re-renders the page as a navigation would.
 */

const nav = vi.hoisted(() => {
  const listeners = new Set<() => void>();
  return {
    path: "/acme/default/dashboard",
    pushes: [] as string[],
    listeners,
    set(next: string) {
      this.path = next;
      for (const listener of listeners) listener();
    },
  };
});

vi.mock("next/navigation", async () => {
  const React = await import("react");
  const subscribe = (listener: () => void) => {
    nav.listeners.add(listener);
    return () => nav.listeners.delete(listener);
  };
  return {
    usePathname: () => React.useSyncExternalStore(subscribe, () => nav.path),
    useParams: () => ({ ds: "default" }),
    useRouter: () => ({
      push: (to: string) => {
        nav.pushes.push(to);
        nav.set(to);
      },
    }),
  };
});

let reduced = false;
const animate = vi.fn();
const scrollIntoView = vi.fn();

beforeEach(() => {
  nav.path = "/acme/default/dashboard";
  nav.pushes = [];
  reduced = false;
  animate.mockClear();
  scrollIntoView.mockClear();
  Object.defineProperty(window, "innerWidth", { configurable: true, value: 1440 });
  Object.defineProperty(window, "innerHeight", { configurable: true, value: 900 });
  Object.defineProperty(document, "visibilityState", { configurable: true, get: () => "visible" });
  vi.stubGlobal("matchMedia", (query: string) => ({
    matches: query === "(prefers-reduced-motion: reduce)" && reduced,
    media: query,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  }));
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
    const spec = this.getAttribute("data-rect");
    if (!spec) return new DOMRect(0, 0, 0, 0);
    const [top = 0, left = 0, width = 0, height = 0] = spec.split(",").map(Number);
    return new DOMRect(left, top, width, height);
  });
  vi.spyOn(Element.prototype, "getClientRects").mockImplementation(function (this: Element) {
    return (this.closest("[hidden]") === null
      ? [new DOMRect(0, 0, 1, 1)]
      : []) as unknown as DOMRectList;
  });
  Element.prototype.scrollIntoView = scrollIntoView;
  (Element.prototype as unknown as { animate: typeof animate }).animate = animate;
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

/** The records page's search arrives after its data, as a real one would. */
function RecordsSearch() {
  const [ready, setReady] = useState(false);
  useEffect(() => {
    const timer = setTimeout(() => {
      setReady(true);
    }, 30);
    return () => {
      clearTimeout(timer);
    };
  }, []);
  return ready ? (
    <input aria-label="Search records" data-tour="records-search" data-rect="200,400,300,40" />
  ) : null;
}

function Page() {
  const [path, setPath] = useState(nav.path);
  useEffect(() => {
    const listener = () => {
      setPath(nav.path);
    };
    nav.listeners.add(listener);
    return () => {
      nav.listeners.delete(listener);
    };
  }, []);
  return (
    <div>
      <button
        type="button"
        data-tour="nav-records"
        data-rect="120,10,180,36"
        onClick={() => {
          nav.set("/acme/default/records");
        }}
      >
        Records
      </button>
      {path.endsWith("/dashboard") && (
        <button type="button" data-tour="new-dataset" data-rect="80,1100,140,36">
          New dataset
        </button>
      )}
      {path.endsWith("/records") && <RecordsSearch />}
    </div>
  );
}

function Starter({ tourId, at }: { tourId: string; at?: string }) {
  const tour = useTour();
  return (
    <button
      type="button"
      onClick={() => {
        tour?.start(tourId, { at });
      }}
    >
      Start {tourId}
    </button>
  );
}

const TOUR: TourDefinition = {
  id: "check",
  version: 3,
  title: "Check",
  steps: [
    {
      id: "make",
      title: "Make a dataset",
      body: "Press New dataset.",
      anchor: "new-dataset",
      completion: { kind: "click" },
      waiting: "Press New dataset to carry on.",
    },
    {
      id: "open",
      title: "Records live here",
      body: "Open Records.",
      anchor: "nav-records",
      completion: { kind: "route", path: ({ org, ds }) => `/${org}/${ds}/records` },
    },
    {
      id: "search",
      title: "Find a record",
      body: "Search here.",
      anchor: "records-search",
      route: ({ org, ds }) => `/${org}/${ds}/records`,
    },
  ],
};

function mount(
  tours: TourDefinition[],
  options: { at?: string; onProgress?: (p: TourProgress) => void } = {},
) {
  const registry = new Map(tours.map((tour) => [tour.id, tour]));
  const first = tours[0];
  if (!first) throw new Error("no tour");
  const view = render(
    <TourProvider org="acme" role="steward" tours={registry} onProgress={options.onProgress}>
      <Page />
      <Starter tourId={first.id} {...(options.at ? { at: options.at } : {})} />
    </TourProvider>,
  );
  return view;
}

async function start(tourId = "check") {
  const button = screen.getByRole("button", { name: `Start ${tourId}` });
  button.focus();
  fireEvent.click(button);
  await waitFor(() => {
    expect(screen.getByTestId("tour-coachmark")).not.toHaveClass("invisible");
  });
}

const coachmark = () => screen.getByTestId("tour-coachmark");
const spotlight = () => screen.getByTestId("tour-spotlight");

describe("anchor present", () => {
  it("spotlights the anchor and puts a labelled, focused dialog beside it", async () => {
    mount([TOUR]);
    await start();
    const dialog = screen.getByRole("dialog", { name: "Make a dataset" });
    expect(dialog).toHaveAttribute("aria-modal", "false");
    expect(dialog).toHaveAttribute("data-layout", "popover");
    expect(dialog).toHaveAccessibleDescription("Press New dataset.");
    expect(dialog).toHaveFocus();
    expect(screen.getByTestId("tour-position")).toHaveTextContent("Step 1 of 3");
    expect(screen.getByTestId("tour-announcer")).toHaveTextContent("Step 1 of 3: Make a dataset");
    // The anchor at (80, 1100) 140x36, padded by 6 on every side.
    expect(spotlight().style.width).toBe("152px");
    expect(spotlight().style.height).toBe("48px");
    expect(spotlight().style.transform).toBe("translate(1094px, 74px)");
    expect(scrollIntoView).toHaveBeenCalledWith(expect.objectContaining({ block: "center" }));
  });

  it("takes no pointer events, so the anchored control stays clickable", async () => {
    mount([TOUR]);
    await start();
    expect(spotlight()).toHaveClass("pointer-events-none");
    const pressed = vi.fn();
    screen.getByRole("button", { name: "New dataset" }).addEventListener("click", pressed);
    fireEvent.click(screen.getByRole("button", { name: "New dataset" }));
    expect(pressed).toHaveBeenCalledOnce();
  });
});

describe("anchor missing", () => {
  it("shows the centred fallback within about three seconds, with Skip", async () => {
    vi.useFakeTimers();
    const lost: TourDefinition = {
      id: "lost",
      version: 1,
      title: "Lost",
      steps: [
        {
          id: "gone",
          title: "Not here",
          body: "Points at nothing.",
          anchor: "nowhere",
          completion: { kind: "click" },
        },
        { id: "after", title: "After", body: "Next one." },
      ],
    };
    mount([lost]);
    fireEvent.click(screen.getByRole("button", { name: "Start lost" }));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(2500);
    });
    expect(coachmark()).toHaveClass("invisible");
    await act(async () => {
      await vi.advanceTimersByTimeAsync(600);
    });
    expect(coachmark()).not.toHaveClass("invisible");
    expect(coachmark()).toHaveAttribute("data-layout", "centred");
    expect(screen.getByTestId("tour-missing")).toHaveTextContent(
      "This part isn't on screen right now.",
    );
    expect(screen.queryByTestId("tour-spotlight")).toBeNull();
    // Its Next waited on a click nobody can make, so it offers Skip instead.
    expect(screen.queryByTestId("tour-next")).toBeNull();
    fireEvent.click(screen.getByTestId("tour-skip"));
    expect(screen.getByRole("dialog", { name: "After" })).toBeInTheDocument();
  });

  it("offers a plain Next when the missing step was not waiting on anything", async () => {
    vi.useFakeTimers();
    const lost: TourDefinition = {
      id: "lost",
      version: 1,
      title: "Lost",
      steps: [{ id: "gone", title: "Not here", body: "x", anchor: "nowhere" }],
    };
    mount([lost]);
    fireEvent.click(screen.getByRole("button", { name: "Start lost" }));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(3100);
    });
    expect(coachmark()).not.toHaveClass("invisible");
    expect(screen.getByTestId("tour-missing")).toBeInTheDocument();
    expect(screen.getByTestId("tour-next")).toBeEnabled();
    expect(screen.queryByTestId("tour-skip")).toBeNull();
  });
});

describe("a step that changes route", () => {
  it("navigates there, then waits for its anchor", async () => {
    mount([TOUR], { at: "search" });
    fireEvent.click(screen.getByRole("button", { name: "Start check" }));
    expect(nav.pushes).toEqual(["/acme/default/records"]);
    // The search lands ~30ms after the page, and the coachmark with it.
    expect(coachmark()).toHaveClass("invisible");
    await waitFor(() => {
      expect(coachmark()).not.toHaveClass("invisible");
    });
    expect(coachmark()).toHaveAttribute("data-step", "search");
    expect(spotlight().style.transform).toBe("translate(394px, 194px)");
  });

  it("does not navigate when the reader is already there", async () => {
    nav.path = "/acme/default/records";
    mount([TOUR], { at: "search" });
    await start();
    expect(nav.pushes).toEqual([]);
  });
});

describe("completion conditions", () => {
  it("a click on the anchor unlocks Next, which then says Done — next", async () => {
    mount([TOUR]);
    await start();
    expect(screen.getByTestId("tour-next")).toBeDisabled();
    expect(screen.getByTestId("tour-next")).toHaveAccessibleDescription(
      "Press New dataset to carry on.",
    );
    // → does nothing while the step waits.
    fireEvent.keyDown(coachmark(), { key: "ArrowRight" });
    expect(coachmark()).toHaveAttribute("data-step", "make");
    fireEvent.click(screen.getByRole("button", { name: "New dataset" }));
    expect(screen.getByTestId("tour-next")).toBeEnabled();
    expect(screen.getByTestId("tour-next")).toHaveTextContent("Done — next");
    expect(screen.queryByTestId("tour-waiting")).toBeNull();
  });

  it("reaching a route unlocks Next, through the very link the step points at", async () => {
    mount([TOUR], { at: "open" });
    await start();
    expect(screen.getByTestId("tour-next")).toBeDisabled();
    fireEvent.click(screen.getByRole("button", { name: "Records" }));
    await waitFor(() => {
      expect(screen.getByTestId("tour-next")).toHaveTextContent("Done — next");
    });
  });

  it("server state unlocks Next once its check comes back true, polled or on its event", async () => {
    let ready = false;
    let poke: (() => void) | null = null;
    const check = vi.fn<(context: TourContext, signal: AbortSignal) => Promise<boolean>>(() =>
      Promise.resolve(ready),
    );
    const server: TourDefinition = {
      id: "server",
      version: 1,
      title: "Server",
      steps: [
        {
          id: "run",
          title: "Run it",
          body: "Start a run.",
          anchor: "new-dataset",
          completion: {
            kind: "server",
            check,
            intervalMs: 60_000,
            subscribe: (_context, recheck) => {
              poke = recheck;
              return () => {
                poke = null;
              };
            },
          },
        },
        { id: "end", title: "End", body: "x" },
      ],
    };
    mount([server]);
    await start("server");
    await waitFor(() => {
      expect(check).toHaveBeenCalledTimes(1);
    });
    expect(check.mock.calls[0]?.[0]).toEqual({
      org: "acme",
      ds: "default",
      role: "steward",
      pathname: "/acme/default/dashboard",
    });
    expect(screen.getByTestId("tour-next")).toBeDisabled();
    ready = true;
    // Whether the subscription was still registered at the first moment the
    // coachmark said the step was done (#1789). A MutationObserver runs right
    // after the commit that writes the text, before React's passive effects:
    // reading `poke` any later only tells whether that flush happened to win
    // the race with waitFor's own drain, which is how this case flaked on CI.
    const atDone: unknown[] = [];
    const watch = new MutationObserver(() => {
      if (atDone.length === 0 && screen.queryByTestId("tour-next")?.textContent === "Done — next") {
        atDone.push(poke);
      }
    });
    watch.observe(document.body, { subtree: true, childList: true, characterData: true });
    act(() => {
      poke?.();
    });
    await waitFor(() => {
      expect(screen.getByTestId("tour-next")).toHaveTextContent("Done — next");
    });
    watch.disconnect();
    // Done: the poll and the subscription were torn down before the step
    // said so, not at some later effect flush.
    expect(atDone).toEqual([null]);
    expect(poke).toBeNull();
  });
});

describe("Exit and resume", () => {
  it("Exit reports last_step, closes, and returns focus to where it was", async () => {
    const progress = vi.fn<(progress: TourProgress) => void>();
    mount([TOUR], { onProgress: progress });
    await start();
    fireEvent.click(screen.getByRole("button", { name: "New dataset" }));
    fireEvent.click(screen.getByTestId("tour-next"), { detail: 1 });
    expect(coachmark()).toHaveAttribute("data-step", "open");
    fireEvent.click(screen.getByTestId("tour-exit"));
    expect(screen.queryByTestId("tour-coachmark")).toBeNull();
    expect(screen.getByRole("button", { name: "Start check" })).toHaveFocus();
    expect(screen.getByTestId("tour-announcer")).toHaveTextContent("");
    expect(progress.mock.calls.map(([event]) => [event.event, event.lastStep])).toEqual([
      ["started", "make"],
      ["moved", "open"],
      ["exited", "open"],
    ]);
    expect(progress).toHaveBeenCalledWith(expect.objectContaining({ tourId: "check", version: 3 }));
  });

  it("starts again at last_step", async () => {
    const progress = vi.fn();
    mount([TOUR], { at: "open", onProgress: progress });
    await start();
    expect(coachmark()).toHaveAttribute("data-step", "open");
    expect(screen.getByTestId("tour-position")).toHaveTextContent("Step 2 of 3");
    expect(progress).toHaveBeenLastCalledWith(
      expect.objectContaining({ event: "started", lastStep: "open" }),
    );
  });

  it("Esc exits from inside the coachmark", async () => {
    const progress = vi.fn();
    mount([TOUR], { onProgress: progress });
    await start();
    fireEvent.keyDown(coachmark(), { key: "Escape" });
    expect(screen.queryByTestId("tour-coachmark")).toBeNull();
    expect(progress).toHaveBeenLastCalledWith(expect.objectContaining({ event: "exited" }));
  });

  it("Finish on the last step reports completion", async () => {
    nav.path = "/acme/default/records";
    const progress = vi.fn();
    mount([TOUR], { at: "search", onProgress: progress });
    await start();
    expect(screen.getByTestId("tour-next")).toHaveTextContent("Finish");
    fireEvent.click(screen.getByTestId("tour-next"));
    expect(screen.queryByTestId("tour-coachmark")).toBeNull();
    expect(progress).toHaveBeenLastCalledWith(
      expect.objectContaining({ event: "completed", lastStep: "search" }),
    );
  });

  it("an unknown tour, or one with no step for this reader, does not start", () => {
    const gated: TourDefinition = {
      id: "admins",
      version: 1,
      title: "Admins",
      steps: [{ id: "only", title: "Only admins", body: "x", roles: ["admin"] }],
    };
    const held: { api: TourApi | null } = { api: null };
    function Grab() {
      held.api = useTour();
      return null;
    }
    render(
      <TourProvider org="acme" role="steward" tours={new Map([["admins", gated]])}>
        <Grab />
      </TourProvider>,
    );
    let started: boolean | undefined;
    act(() => {
      started = held.api?.start("admins");
    });
    expect(started).toBe(false);
    act(() => {
      started = held.api?.start("nope");
    });
    expect(started).toBe(false);
    expect(held.api?.active).toBeNull();
  });
});

describe("keyboard", () => {
  it("← and → are Back and Next, and a keyboard step does not animate", async () => {
    mount([TOUR]);
    await start();
    fireEvent.click(screen.getByRole("button", { name: "New dataset" }));
    fireEvent.keyDown(coachmark(), { key: "ArrowRight" });
    expect(coachmark()).toHaveAttribute("data-step", "open");
    expect(coachmark()).toHaveFocus();
    fireEvent.keyDown(coachmark(), { key: "ArrowLeft" });
    expect(coachmark()).toHaveAttribute("data-step", "make");
    expect(animate).not.toHaveBeenCalled();
  });

  it("a button pressed from the keyboard counts as a keyboard step", async () => {
    mount([TOUR]);
    await start();
    fireEvent.click(screen.getByRole("button", { name: "New dataset" }));
    fireEvent.click(screen.getByTestId("tour-next"), { detail: 0 });
    expect(coachmark()).toHaveAttribute("data-step", "open");
    expect(animate).not.toHaveBeenCalled();
  });
});

describe("motion", () => {
  it("a pointer step moves the spotlight by transform alone", async () => {
    mount([TOUR]);
    await start();
    fireEvent.click(screen.getByRole("button", { name: "New dataset" }));
    fireEvent.click(screen.getByTestId("tour-next"), { detail: 1 });
    expect(animate).toHaveBeenCalledOnce();
    const [frames, options] = animate.mock.calls[0] as [Keyframe[], KeyframeAnimationOptions];
    expect(options).toMatchObject({ id: "tour-spotlight", duration: 200 });
    expect(frames.flatMap((frame) => Object.keys(frame))).toEqual(["transform", "transform"]);
    // From the New dataset button's box to the Records link's.
    expect(frames[1]).toEqual({ transform: "translate(4px, 114px) scale(1, 1)" });
  });

  it("is instant under reduced motion", async () => {
    reduced = true;
    mount([TOUR]);
    await start();
    fireEvent.click(screen.getByRole("button", { name: "New dataset" }));
    fireEvent.click(screen.getByTestId("tour-next"), { detail: 1 });
    expect(coachmark()).toHaveAttribute("data-step", "open");
    expect(animate).not.toHaveBeenCalled();
  });
});

describe("layout", () => {
  it("repositions on resize", async () => {
    mount([TOUR]);
    await start();
    const before = coachmark().style.top;
    expect(spotlight().style.transform).toBe("translate(1094px, 74px)");
    const anchor = screen.getByRole("button", { name: "New dataset" });
    anchor.setAttribute("data-rect", "300,600,140,36");
    act(() => {
      window.dispatchEvent(new Event("resize"));
    });
    expect(spotlight().style.transform).toBe("translate(594px, 294px)");
    expect(coachmark().style.top).not.toBe(before);
    expect(coachmark().style.top).toBe(`${String(300 + 36 + 6 + 12)}px`);
  });

  it("repositions on scroll", async () => {
    mount([TOUR]);
    await start();
    screen.getByRole("button", { name: "New dataset" }).setAttribute("data-rect", "40,1100,140,36");
    act(() => {
      window.dispatchEvent(new Event("scroll"));
    });
    expect(spotlight().style.transform).toBe("translate(1094px, 34px)");
  });

  it("is a sheet on a phone, at the top when the anchor is down in the tab bar", async () => {
    Object.defineProperty(window, "innerWidth", { configurable: true, value: 390 });
    Object.defineProperty(window, "innerHeight", { configurable: true, value: 844 });
    // The sheet's own height decides whether it would cover the anchor.
    const height = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "offsetHeight");
    Object.defineProperty(HTMLElement.prototype, "offsetHeight", {
      configurable: true,
      get(this: HTMLElement) {
        return this.dataset.testid === "tour-coachmark" ? 200 : 0;
      },
    });
    try {
      mount([TOUR], { at: "open" });
      screen.getByRole("button", { name: "Records" }).setAttribute("data-rect", "788,100,97,56");
      await start();
      expect(coachmark()).toHaveAttribute("data-layout", "sheet-top");
      expect(coachmark().style.top).toBe("");
    } finally {
      if (height) Object.defineProperty(HTMLElement.prototype, "offsetHeight", height);
    }
  });

  it("is a bottom sheet on a phone when the anchor is clear of it", async () => {
    Object.defineProperty(window, "innerWidth", { configurable: true, value: 390 });
    mount([TOUR]);
    screen.getByRole("button", { name: "New dataset" }).setAttribute("data-rect", "200,40,140,36");
    await start();
    expect(coachmark()).toHaveAttribute("data-layout", "sheet-bottom");
  });

  it("looks for the anchor again when it leaves the page", async () => {
    mount([TOUR]);
    await start();
    fireEvent.click(screen.getByRole("button", { name: "New dataset" }));
    // Leaving the dashboard removes the anchor the step points at.
    act(() => {
      nav.set("/acme/default/records");
    });
    await waitFor(() => {
      expect(coachmark()).toHaveClass("invisible");
    });
  });
});

describe("skipIf", () => {
  it("passes over a step whose condition holds on arrival", async () => {
    const skipping: TourDefinition = {
      id: "skip",
      version: 1,
      title: "Skip",
      steps: [
        { id: "a", title: "A", body: "a" },
        { id: "b", title: "B", body: "b", skipIf: () => Promise.resolve(true) },
        { id: "c", title: "C", body: "c", skipIf: () => false },
      ],
    };
    mount([skipping]);
    await start("skip");
    fireEvent.click(screen.getByTestId("tour-next"), { detail: 1 });
    await waitFor(() => {
      expect(coachmark()).toHaveAttribute("data-step", "c");
    });
    expect(coachmark()).not.toHaveClass("invisible");
    expect(coachmark()).toHaveAttribute("data-layout", "centred");
  });
});

describe("steps that span a flow (#1406)", () => {
  it("moves on by itself when a step's completing click takes the reader elsewhere", async () => {
    const flow: TourDefinition = {
      id: "flow",
      version: 1,
      title: "Flow",
      steps: [
        {
          id: "go",
          title: "Open Records",
          body: "x",
          anchor: "nav-records",
          completion: { kind: "click" },
          advance: "auto",
        },
        // No route: the click above is what brings the reader here.
        { id: "there", title: "Search", body: "x", anchor: "records-search", route: () => null },
      ],
    };
    mount([flow]);
    await start("flow");
    fireEvent.click(screen.getByRole("button", { name: "Records" }), { detail: 1 });
    await waitFor(() => {
      expect(coachmark()).toHaveAttribute("data-step", "there");
    });
    // It followed the link rather than pushing a route of its own.
    expect(nav.pushes).toEqual([]);
    await waitFor(() => {
      expect(coachmark()).not.toHaveClass("invisible");
    });
  });

  it("counts a click on any of the anchors a step names", async () => {
    const either: TourDefinition = {
      id: "either",
      version: 1,
      title: "Either",
      steps: [
        {
          id: "pick",
          title: "Pick one",
          body: "x",
          anchor: "new-dataset",
          completion: { kind: "click", anchor: ["nav-records", "new-dataset"] },
        },
        { id: "end", title: "End", body: "x" },
      ],
    };
    mount([either]);
    await start("either");
    expect(screen.getByTestId("tour-next")).toBeDisabled();
    fireEvent.click(screen.getByRole("button", { name: "Records" }));
    expect(screen.getByTestId("tour-next")).toHaveTextContent("Done — next");
  });

  it("offers Skip ahead while a step waits, and jumps to the step it names", async () => {
    const slow: TourDefinition = {
      id: "slow",
      version: 1,
      title: "Slow",
      steps: [
        {
          id: "run",
          title: "Watch the run",
          body: "x",
          anchor: "new-dataset",
          completion: { kind: "server", check: () => Promise.resolve(false), intervalMs: 60_000 },
          skipAhead: { to: "api", label: "Skip ahead to the API" },
        },
        { id: "review", title: "Review", body: "x" },
        { id: "api", title: "Use the API", body: "x" },
        { id: "done", title: "You've done the whole loop", body: "x", closing: true },
      ],
    };
    mount([slow]);
    await start("slow");
    expect(screen.getByTestId("tour-position")).toHaveTextContent("Step 1 of 3");
    fireEvent.click(screen.getByTestId("tour-skip-ahead"), { detail: 1 });
    expect(coachmark()).toHaveAttribute("data-step", "api");
    expect(screen.queryByTestId("tour-skip-ahead")).toBeNull();
    fireEvent.click(screen.getByTestId("tour-next"), { detail: 1 });
    // The closing card says no position, and its announcement is its title.
    expect(coachmark()).toHaveAttribute("data-step", "done");
    expect(screen.queryByTestId("tour-position")).toBeNull();
    expect(screen.getByTestId("tour-announcer")).toHaveTextContent("You've done the whole loop");
    expect(screen.getByTestId("tour-next")).toHaveTextContent("Finish");
  });

  it("stays put for a route that answers null", async () => {
    const stay: TourDefinition = {
      id: "stay",
      version: 1,
      title: "Stay",
      steps: [{ id: "here", title: "Here", body: "x", anchor: "new-dataset", route: () => null }],
    };
    mount([stay]);
    await start("stay");
    expect(nav.pushes).toEqual([]);
    expect(coachmark()).toHaveAttribute("data-step", "here");
  });
});

describe("a sheet on a phone", () => {
  it("pads the page by its height while open, so nothing stays under it", async () => {
    Object.defineProperty(window, "innerWidth", { configurable: true, value: 390 });
    Object.defineProperty(window, "innerHeight", { configurable: true, value: 844 });
    const height = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "offsetHeight");
    Object.defineProperty(HTMLElement.prototype, "offsetHeight", {
      configurable: true,
      get(this: HTMLElement) {
        return this.dataset.testid === "tour-coachmark" ? 180 : 0;
      },
    });
    try {
      mount([TOUR]);
      screen
        .getByRole("button", { name: "New dataset" })
        .setAttribute("data-rect", "200,40,140,36");
      await start();
      expect(coachmark()).toHaveAttribute("data-layout", "sheet-bottom");
      expect(document.body.style.paddingBottom).toBe("180px");
      fireEvent.click(screen.getByTestId("tour-exit"));
      expect(document.body.style.paddingBottom).toBe("");
    } finally {
      if (height) Object.defineProperty(HTMLElement.prototype, "offsetHeight", height);
    }
  });
});

describe("following the reader", () => {
  it("decides a step's route once, on entering it, and never pulls the reader back", async () => {
    nav.path = "/acme/default/records";
    const stay: TourDefinition = {
      id: "stay",
      version: 1,
      title: "Stay",
      steps: [
        {
          id: "here",
          title: "Here",
          body: "x",
          anchor: "nav-records",
          route: ({ org, ds }) => `/${org}/${ds}/records`,
        },
      ],
    };
    mount([stay]);
    await start("stay");
    expect(nav.pushes).toEqual([]);
    // The reader moves on by themselves (the source wizard taking them to
    // their run): the tour follows, it does not send them back.
    act(() => {
      nav.set("/acme/default/runs/01abc");
    });
    await waitFor(() => {
      expect(coachmark()).toHaveAttribute("data-step", "here");
    });
    expect(nav.pushes).toEqual([]);
  });
});

describe("steps prepared from the workspace (#1407)", () => {
  it("leaves out a step whose screen would be empty, and counts only what is left", async () => {
    const prepared: TourDefinition = {
      id: "prepared",
      version: 1,
      title: "Prepared",
      steps: [
        { id: "home", title: "Home", body: "x" },
        { id: "empty", title: "Empty", body: "x", prepare: () => Promise.resolve(null) },
        {
          id: "broken",
          title: "Broken",
          body: "x",
          prepare: () => Promise.reject(new Error("the read failed")),
        },
        { id: "who", title: "Who to ask", body: "x" },
      ],
    };
    mount([prepared]);
    await start("prepared");
    expect(screen.getByTestId("tour-position")).toHaveTextContent("Step 1 of 2");
    fireEvent.click(screen.getByTestId("tour-next"), { detail: 1 });
    expect(coachmark()).toHaveAttribute("data-step", "who");
    expect(screen.getByTestId("tour-position")).toHaveTextContent("Step 2 of 2");
  });

  it("words a step and points it at the real example it found", async () => {
    nav.path = "/acme/default/dashboard";
    const check = vi.fn(() => Promise.resolve(false));
    const pointed: TourDefinition = {
      id: "pointed",
      version: 1,
      title: "Pointed",
      steps: [
        {
          id: "record",
          title: "A record",
          body: "x",
          anchor: "records-search",
          completion: { kind: "server", check },
          prepare: (context) =>
            Promise.resolve({
              title: `${context.org}'s busiest record`,
              route: `/${context.org}/${context.ds}/records`,
              completion: null,
            }),
        },
      ],
    };
    mount([pointed]);
    fireEvent.click(screen.getByRole("button", { name: "Start pointed" }));
    await waitFor(() => {
      expect(coachmark()).not.toHaveClass("invisible");
    });
    expect(screen.getByRole("dialog", { name: "acme's busiest record" })).toBeInTheDocument();
    expect(nav.pushes).toEqual(["/acme/default/records"]);
    // Its wait was dropped: nothing to poll, and Next is open.
    expect(check).not.toHaveBeenCalled();
    expect(screen.getByTestId("tour-next")).toBeEnabled();
  });

  it("starts over at the first step when the step to resume at was left out", async () => {
    const resumed: TourDefinition = {
      id: "resumed",
      version: 1,
      title: "Resumed",
      steps: [
        { id: "home", title: "Home", body: "x" },
        { id: "gone", title: "Gone", body: "x", prepare: () => Promise.resolve(null) },
      ],
    };
    mount([resumed], { at: "gone" });
    await start("resumed");
    expect(coachmark()).toHaveAttribute("data-step", "home");
  });

  it("shows nothing when every step is left out", async () => {
    const none: TourDefinition = {
      id: "none",
      version: 1,
      title: "None",
      steps: [{ id: "only", title: "Only", body: "x", prepare: () => Promise.resolve(null) }],
    };
    mount([none]);
    fireEvent.click(screen.getByRole("button", { name: "Start none" }));
    await act(async () => {
      await Promise.resolve();
    });
    expect(screen.queryByTestId("tour-coachmark")).toBeNull();
  });
});
