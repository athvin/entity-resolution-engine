"use client";

import { useEffect, useRef, type RefObject } from "react";

/** How the person last acted on the page. */
export type InputModality = "keyboard" | "pointer";

const MODIFIERS = new Set(["Shift", "Control", "Alt", "Meta", "CapsLock"]);

/**
 * The last input modality, read at the moment a change is made (#1403).
 *
 * motion.md's gate: a keyboard-initiated action is a disqualifier for motion,
 * so a step taken with Enter or Space changes state without moving. Read
 * `.current` when dispatching the change — not during render — and animate
 * only when it says `pointer`. It starts as `keyboard`, the still answer, so
 * nothing moves until a pointer has actually been used.
 *
 * Listened for in the capture phase on the document, so a handler that stops
 * propagation cannot hide the press from it.
 */
export function useInputModality(): RefObject<InputModality> {
  const last = useRef<InputModality>("keyboard");
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (!MODIFIERS.has(event.key)) last.current = "keyboard";
    };
    const onPointer = () => {
      last.current = "pointer";
    };
    document.addEventListener("keydown", onKey, true);
    document.addEventListener("pointerdown", onPointer, true);
    return () => {
      document.removeEventListener("keydown", onKey, true);
      document.removeEventListener("pointerdown", onPointer, true);
    };
  }, []);
  return last;
}
