import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";

import { useInputModality } from "@/lib/use-input-modality";

/**
 * The last input modality (#1403): what decides whether a /welcome beat may
 * move. A key press keeps it still, a pointer may move it, and nothing moves
 * before a pointer has been used at all.
 */

afterEach(() => {
  cleanup();
});

describe("useInputModality", () => {
  it("starts as keyboard, the still answer", () => {
    const { result } = renderHook(() => useInputModality());
    expect(result.current.current).toBe("keyboard");
  });

  it("follows the last pointer press and the last key press", () => {
    const { result } = renderHook(() => useInputModality());
    act(() => {
      document.dispatchEvent(new Event("pointerdown"));
    });
    expect(result.current.current).toBe("pointer");
    act(() => {
      document.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter" }));
    });
    expect(result.current.current).toBe("keyboard");
  });

  it("ignores a modifier on its own, which is often held while clicking", () => {
    const { result } = renderHook(() => useInputModality());
    act(() => {
      document.dispatchEvent(new Event("pointerdown"));
      document.dispatchEvent(new KeyboardEvent("keydown", { key: "Shift" }));
    });
    expect(result.current.current).toBe("pointer");
  });

  it("stops listening once unmounted", () => {
    const { result, unmount } = renderHook(() => useInputModality());
    const ref = result.current;
    unmount();
    act(() => {
      document.dispatchEvent(new Event("pointerdown"));
    });
    expect(ref.current).toBe("keyboard");
  });
});
