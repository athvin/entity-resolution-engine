import { fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import TourOffer from "@/components/tour/tour-offer";

/**
 * The first-run offer card (#1404): what it says, that it reports itself
 * shown exactly once, and how it leaves — a fade after a pointer press,
 * at once from the keyboard or with motion off.
 */

let reduced = false;

beforeEach(() => {
  reduced = false;
  Object.defineProperty(document, "visibilityState", { configurable: true, get: () => "visible" });
  vi.stubGlobal("matchMedia", (query: string) => ({
    matches: query === "(prefers-reduced-motion: reduce)" && reduced,
    media: query,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  }));
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

function mount(overrides: Partial<React.ComponentProps<typeof TourOffer>> = {}) {
  const props = {
    kind: "member" as const,
    workspace: "Globex",
    resuming: false,
    onShown: vi.fn(),
    onStart: vi.fn(),
    onSkip: vi.fn(),
    ...overrides,
  };
  const view = render(<TourOffer {...props} />);
  return { ...props, ...view };
}

describe("TourOffer", () => {
  it("is a labelled region in the marketing scope, naming the workspace", () => {
    mount();
    const card = screen.getByRole("region", {
      name: "New to Globex's workspace? Take a 2-minute look around.",
    });
    expect(card).toHaveClass("marketing-site");
    expect(screen.getByTestId("tour-offer-start")).toHaveTextContent("Start tour");
    expect(screen.getByTestId("tour-offer-skip")).toHaveTextContent("Skip, I'll explore");
  });

  it("offers to resume when the tour was left part-way", () => {
    mount({ kind: "founder", workspace: "Acme", resuming: true });
    expect(screen.getByRole("heading")).toHaveTextContent("Pick up the Acme tour?");
    expect(screen.getByTestId("tour-offer-start")).toHaveTextContent("Resume tour");
  });

  it("reports itself shown once, however often it renders", () => {
    const { onShown, rerender, ...props } = mount();
    rerender(<TourOffer {...props} onShown={onShown} workspace="Globex Inc" />);
    expect(onShown).toHaveBeenCalledOnce();
  });

  it("Start hands over to the tour", () => {
    const { onStart, onSkip } = mount();
    fireEvent.click(screen.getByTestId("tour-offer-start"));
    expect(onStart).toHaveBeenCalledOnce();
    expect(onSkip).not.toHaveBeenCalled();
  });

  it("a pointer Skip fades, and leaves when the fade ends", () => {
    const { onSkip } = mount();
    fireEvent.click(screen.getByTestId("tour-offer-skip"), { detail: 1 });
    expect(onSkip).not.toHaveBeenCalled();
    const card = screen.getByTestId("tour-offer");
    expect(card).toHaveClass("animate-fade-out");
    // jsdom has no AnimationEvent, so React listens for the WebKit-prefixed
    // name there; a browser fires the plain one.
    fireEvent(card, new Event("webkitAnimationEnd", { bubbles: true }));
    expect(onSkip).toHaveBeenCalledOnce();
  });

  it("a fade that never reports ending still leaves", () => {
    vi.useFakeTimers();
    const { onSkip } = mount();
    fireEvent.click(screen.getByTestId("tour-offer-skip"), { detail: 1 });
    vi.advanceTimersByTime(400);
    expect(onSkip).toHaveBeenCalled();
  });

  it("a keyboard Skip leaves at once", () => {
    const { onSkip } = mount();
    fireEvent.click(screen.getByTestId("tour-offer-skip"), { detail: 0 });
    expect(onSkip).toHaveBeenCalledOnce();
    expect(screen.getByTestId("tour-offer")).not.toHaveClass("animate-fade-out");
  });

  it("leaves at once under reduced motion", () => {
    reduced = true;
    const { onSkip } = mount();
    fireEvent.click(screen.getByTestId("tour-offer-skip"), { detail: 1 });
    expect(onSkip).toHaveBeenCalledOnce();
  });

  it("keeps its scene out of the accessibility tree", () => {
    const { container } = mount();
    expect(container.querySelector(".tour-offer-scene")).toHaveAttribute("aria-hidden");
  });
});
