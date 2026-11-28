import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { useMotionAllowed, useObservedChange, usePageVisible } from "@/lib/use-motion";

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
