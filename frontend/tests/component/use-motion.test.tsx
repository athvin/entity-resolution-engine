import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import {
  LEAVE_MS,
  useArrivals,
  useLeaving,
  useMotionAllowed,
  useObservedChange,
  usePageVisible,
} from "@/lib/use-motion";

// jsdom has no `matchMedia`, and its `visibilityState` is fixed, so both are
// driven by hand: the hooks read them through `useSyncExternalStore`, and each
// setter below fires the event a browser would.
let visibility: DocumentVisibilityState = "visible";
let reduced = false;
const mediaListeners = new Set<() => void>();

function setVisibility(next: DocumentVisibilityState) {
  act(() => {
    visibility = next;
    document.dispatchEvent(new Event("visibilitychange"));
  });
}

function setReduced(next: boolean) {
  act(() => {
    reduced = next;
    for (const listener of mediaListeners) listener();
  });
}

beforeEach(() => {
  visibility = "visible";
  reduced = false;
  Object.defineProperty(document, "visibilityState", {
    configurable: true,
    get: () => visibility,
  });
  vi.stubGlobal("matchMedia", (query: string) => ({
    matches: query === "(prefers-reduced-motion: reduce)" && reduced,
    media: query,
    addEventListener: (_type: string, listener: () => void) => mediaListeners.add(listener),
    removeEventListener: (_type: string, listener: () => void) => mediaListeners.delete(listener),
  }));
});

afterEach(() => {
  vi.unstubAllGlobals();
  mediaListeners.clear();
});

describe("useObservedChange", () => {
  const observe = (value: string) =>
    renderHook(({ current }) => useObservedChange(current), { initialProps: { current: value } });

  it("never counts the first value, so a freshly loaded surface is still", () => {
    const { result, rerender } = observe("none");
    expect(result.current).toBe(0);
    rerender({ current: "none" });
    expect(result.current).toBe(0);
  });

  it("counts each change seen while the page is visible, once", () => {
    const { result, rerender } = observe("none");
    rerender({ current: "running" });
    expect(result.current).toBe(1);
    rerender({ current: "running" });
    expect(result.current).toBe(1);
    rerender({ current: "succeeded" });
    expect(result.current).toBe(2);
  });

  it("starts again at zero after a remount", () => {
    const first = observe("none");
    first.rerender({ current: "running" });
    expect(first.result.current).toBe(1);
    first.unmount();
    expect(observe("running").result.current).toBe(0);
  });

  // The case that makes this "seen while watching" rather than "changed":
  // the reader comes back to the new state at rest, not to an animation of
  // something that happened while they were away.
  it("absorbs a change made while the tab is hidden, and never replays it", () => {
    const { result, rerender } = observe("none");
    setVisibility("hidden");
    rerender({ current: "running" });
    expect(result.current).toBe(0);
    setVisibility("visible");
    expect(result.current).toBe(0);
    rerender({ current: "succeeded" });
    expect(result.current).toBe(1);
  });

  it("treats data arriving as the first value, not as a change", () => {
    const { result, rerender } = renderHook(({ current }) => useObservedChange(current), {
      initialProps: { current: undefined as string | undefined },
    });
    rerender({ current: "running" });
    expect(result.current).toBe(0);
    rerender({ current: "succeeded" });
    expect(result.current).toBe(1);
  });

  it("uses the equality it is given, so a refetched object with the same content is no change", () => {
    const sameRow = (a: { state: string }, b: { state: string }) => a.state === b.state;
    const { result, rerender } = renderHook(({ current }) => useObservedChange(current, sameRow), {
      initialProps: { current: { state: "running" } },
    });
    rerender({ current: { state: "running" } });
    expect(result.current).toBe(0);
    rerender({ current: { state: "failed" } });
    expect(result.current).toBe(1);
  });
});

describe("usePageVisible", () => {
  it("follows the page's visibility", () => {
    const { result } = renderHook(() => usePageVisible());
    expect(result.current).toBe(true);
    setVisibility("hidden");
    expect(result.current).toBe(false);
  });
});

describe("useMotionAllowed", () => {
  it("allows motion only while the tab is visible and the reader has not asked for less", () => {
    const { result } = renderHook(() => useMotionAllowed());
    expect(result.current).toBe(true);
    setReduced(true);
    expect(result.current).toBe(false);
    setReduced(false);
    expect(result.current).toBe(true);
    setVisibility("hidden");
    expect(result.current).toBe(false);
  });
});

describe("useLeaving", () => {
  const keyOf = (row: string) => row;
  const leave = (initial: string[]) =>
    renderHook(({ rows }) => useLeaving(rows, keyOf).rows, { initialProps: { rows: initial } });

  it("keeps a departed row in its old place for its exit, then drops it", () => {
    vi.useFakeTimers();
    try {
      const { result, rerender } = leave(["a", "b", "c"]);
      expect(result.current.every((entry) => !entry.leaving)).toBe(true);
      rerender({ rows: ["a", "c"] });
      expect(result.current).toEqual([
        { row: "a", leaving: false },
        { row: "b", leaving: true },
        { row: "c", leaving: false },
      ]);
      act(() => {
        vi.advanceTimersByTime(LEAVE_MS);
      });
      expect(result.current).toEqual([
        { row: "a", leaving: false },
        { row: "c", leaving: false },
      ]);
    } finally {
      vi.useRealTimers();
    }
  });

  it("treats the data landing as where it starts, not as departures", () => {
    const { result, rerender } = renderHook(({ rows }) => useLeaving(rows, keyOf).rows, {
      initialProps: { rows: undefined as string[] | undefined },
    });
    expect(result.current).toEqual([]);
    rerender({ rows: ["a", "b"] });
    expect(result.current.every((entry) => !entry.leaving)).toBe(true);
  });

  it("lets a row go as soon as its exit reports ending", () => {
    const { result, rerender } = renderHook(({ rows }) => useLeaving(rows, keyOf), {
      initialProps: { rows: ["a", "b"] },
    });
    rerender({ rows: ["a"] });
    expect(result.current.rows).toEqual([
      { row: "a", leaving: false },
      { row: "b", leaving: true },
    ]);
    act(() => {
      result.current.settle("b");
    });
    expect(result.current.rows).toEqual([{ row: "a", leaving: false }]);
  });

  it("drops a departure at once under reduced motion, or in a hidden tab", () => {
    setReduced(true);
    const reducedRun = leave(["a", "b"]);
    reducedRun.rerender({ rows: ["a"] });
    expect(reducedRun.result.current).toEqual([{ row: "a", leaving: false }]);
    setReduced(false);
    setVisibility("hidden");
    const hiddenRun = leave(["a", "b"]);
    hiddenRun.rerender({ rows: ["a"] });
    expect(hiddenRun.result.current).toEqual([{ row: "a", leaving: false }]);
  });
});

describe("useArrivals", () => {
  const arrive = (initial: string[]) =>
    renderHook(({ keys }) => useArrivals(keys), { initialProps: { keys: initial } });

  it("marks only keys that arrive while watching, never the first ones", () => {
    const { result, rerender } = arrive(["e1", "e2"]);
    expect([...result.current]).toEqual([]);
    rerender({ keys: ["e1", "e2", "e3"] });
    expect([...result.current]).toEqual(["e3"]);
  });

  it("treats the data landing as where it starts, not as arrivals", () => {
    const { result, rerender } = renderHook(({ keys }) => useArrivals(keys), {
      initialProps: { keys: undefined as string[] | undefined },
    });
    rerender({ keys: ["e1", "e2"] });
    expect([...result.current]).toEqual([]);
    rerender({ keys: ["e1", "e2", "e3"] });
    expect([...result.current]).toEqual(["e3"]);
  });

  it("absorbs an arrival in a hidden tab", () => {
    const { result, rerender } = arrive(["e1"]);
    setVisibility("hidden");
    rerender({ keys: ["e1", "e2"] });
    setVisibility("visible");
    rerender({ keys: ["e1", "e2"] });
    expect([...result.current]).toEqual([]);
  });
});
