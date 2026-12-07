import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";

import { AuditStory } from "@/components/marketing/demo/audit-story";

/**
 * jsdom has no IntersectionObserver, matchMedia or Element.animate, so the
 * film never plays itself here: these tests drive it the way a visitor with
 * a keyboard could, through the step rail and the in-stage controls. The
 * timing is the Playwright tier's (marketing-scenes.spec.ts).
 */
describe("the home audit", () => {
  afterEach(cleanup);

  const audit = () => screen.getByTestId("marketing-audit");
  const status = () => screen.getByRole("status");
  const calls = () => screen.getByRole("group", { name: /^Your call on |queue is clear/ });
  const merge = () => within(calls()).getByRole("button", { name: "Merge" });
  const keep = () => within(calls()).getByRole("button", { name: "Keep separate" });
  const rules = () =>
    within(screen.getByText("Rules written").parentElement ?? document.body).getAllByRole(
      "listitem",
    );
  const entities = () => screen.getByText("Entities").parentElement?.querySelector("strong");
  const toQueue = () => {
    render(<AuditStory onRunning={vi.fn()} />);
    fireEvent.click(screen.getByRole("button", { name: "Step 2: Your calls" }));
    expect(audit()).toHaveAttribute("data-scene", "call");
  };

  // Without JavaScript the poster is the whole story, and no control that
  // needs a script is in the HTML to do nothing.
  it("server-renders the poster with the whole story and no dead controls", () => {
    const html = renderToStaticMarkup(<AuditStory onRunning={() => undefined} />);
    expect(html).toContain('data-scene="holds"');
    expect(html).toContain('data-still="true"');
    expect(html).toContain("Kept apart by your never-match rule");
    expect(html).toContain("unmerged Meridian Supply Ltd");
    expect(html).toContain("merged Meridian Supply (91% sure: the name and street agree)");
    expect(html).toContain("Decided by AI · 91% sure");
    expect(html).not.toContain("<button");
    expect(html).not.toContain('type="checkbox"');
  });

  it("decides the stack by hand: each call writes its rule and changes the count", () => {
    toQueue();
    expect(status()).toHaveTextContent(
      "Your call on Meridian Supply. 0.93 sits in your review band",
    );
    expect(calls()).toHaveAccessibleName("Your call on Meridian Supply");
    expect(entities()).toHaveTextContent("6");
    // With AI off, no recommendation is read out.
    const why = document.querySelector('[data-pair="meridian"] [data-for="ai"]');
    expect(why).toHaveAttribute("aria-hidden", "true");

    fireEvent.click(merge());
    expect(entities()).toHaveTextContent("5");
    expect(rules()[0]).toHaveTextContent("= Always match");
    expect(rules()[0]).toHaveTextContent("Your call");
    // The next pair comes to the top, and the same two controls decide it.
    expect(calls()).toHaveAccessibleName("Your call on Wrenfield");
    fireEvent.click(keep());
    expect(entities()).toHaveTextContent("5");
    expect(rules()[1]).toHaveTextContent("⊘ Never match");
    fireEvent.click(keep());
    expect(audit()).toHaveAttribute("data-scene", "called");
    expect(status()).toHaveTextContent("Queue clear: 3 rules written");
    const history = screen.getByRole("complementary", { name: "History" });
    expect(history).toHaveTextContent("merged Meridian Supply. Always-match rule written.");
    expect(history).toHaveTextContent("kept Wrenfield separate. Never-match rule written.");
  });

  it("lets AI decide the sure pairs within the policy, credits them, and undoes them for good", () => {
    toQueue();
    const aiDecide = () => screen.getByRole("button", { name: "Let AI decide" });
    fireEvent.click(aiDecide());
    expect(aiDecide()).toHaveAttribute("aria-pressed", "true");
    // The policy decides the two pairs AI is sure about, credited to it.
    expect(entities()).toHaveTextContent("5");
    expect(rules()[0]).toHaveTextContent("Decided by AI · 91% sure");
    expect(rules()[1]).toHaveTextContent("Decided by AI · 87% sure");
    expect(status()).toHaveTextContent("AI decided 2 pairs at 85% sure or more");
    // The pair the AI is not sure about stays in the queue for the person.
    expect(audit()).toHaveAttribute("data-scene", "call");
    expect(calls()).toHaveAccessibleName("Your call on Fennick & Rowe");
    expect(screen.getByText("Decides at 85% sure or more")).toBeInTheDocument();

    // Undo hands the pair back for good.
    fireEvent.click(
      screen.getByRole("button", { name: "Undo the AI's decision on Meridian Supply" }),
    );
    expect(entities()).toHaveTextContent("6");
    expect(calls()).toHaveAccessibleName("Your call on Meridian Supply");
    expect(status()).toHaveTextContent("You undid the AI's decision on Meridian Supply");
    fireEvent.click(keep());
    expect(rules()[0]).toHaveTextContent("Your call · AI's undone");
    fireEvent.click(keep());
    expect(audit()).toHaveAttribute("data-scene", "called");
    expect(rules()[2]).toHaveTextContent("Your call · AI left it to you");
    // The record credits each call to whoever made it (the invisible list
    // beside it only reserves the card's height).
    const record = screen
      .getByRole("complementary", { name: "History" })
      .querySelector<HTMLElement>("ol:not(.audit-history-ghost)");
    expect(record && within(record).getAllByText("AI")).toHaveLength(1);
    expect(record && within(record).getAllByText("You")).toHaveLength(2);
    expect(record).toHaveTextContent("kept Wrenfield separate (87% sure");
    expect(record).toHaveTextContent("kept Fennick & Rowe separate, which AI left to you");
  });

  it("takes a person's call back, and turning AI off hands its decisions back", () => {
    toQueue();
    fireEvent.click(keep());
    expect(rules()[0]).toHaveTextContent("Your call");
    fireEvent.click(screen.getByRole("button", { name: "Let AI decide" }));
    // A person's call stands: the policy decides only what is still open.
    expect(rules()[0]).toHaveTextContent("⊘ Never match");
    expect(rules()[0]).not.toHaveTextContent("Decided by AI");
    expect(rules()[1]).toHaveTextContent("Decided by AI · 87% sure");

    fireEvent.click(screen.getByRole("button", { name: "Take back the call on Meridian Supply" }));
    expect(rules()[0]).toHaveTextContent("Decided by AI · 91% sure");
    fireEvent.click(screen.getByRole("button", { name: "You decide" }));
    expect(rules()[0]).toHaveTextContent("Waiting for a call");
    expect(rules()[1]).toHaveTextContent("Waiting for a call");
    expect(calls()).toHaveAccessibleName("Your call on Meridian Supply");
    expect(entities()).toHaveTextContent("6");
  });

  it("takes the usual calls through the unmerge to the next run", () => {
    toQueue();
    fireEvent.click(merge());
    fireEvent.click(keep());
    fireEvent.click(keep());
    fireEvent.click(screen.getByRole("button", { name: "Step 3: Unmerge" }));
    const unmerge = screen.getByRole("button", { name: /^Unmerge .*selected$/ });
    expect(unmerge).toBeDisabled();
    fireEvent.click(screen.getByRole("checkbox", { name: /Meridian Supply Ltd/ }));
    expect(unmerge).toBeEnabled();
    expect(unmerge).toHaveTextContent("Unmerge 1 selected");
    fireEvent.click(unmerge);
    expect(audit()).toHaveAttribute("data-scene", "unmerged");
    expect(status()).toHaveTextContent("One never-match rule is written");
    const history = screen.getByRole("complementary", { name: "History" });
    expect(history).toHaveTextContent("unmerged Meridian Supply Ltd");

    fireEvent.click(screen.getByRole("button", { name: "Step 4: It holds" }));
    expect(audit()).toHaveAttribute("data-scene", "holds");
    expect(screen.getByText("Joined by your always-match rule")).toBeVisible();
    expect(screen.getByText("Kept apart by your never-match rule")).toBeVisible();
  });

  it("keeps Meridian's pair apart through to the next run", () => {
    toQueue();
    fireEvent.click(keep());
    fireEvent.click(screen.getByRole("button", { name: "Step 4: It holds" }));
    expect(screen.getByText(/Kept apart by your never-match rule, as E-2077/)).toBeVisible();
  });

  // Only the current shot can be reached: the others keep their place in the
  // window, out of the accessibility tree and the tab order. In the queue,
  // only the pair on top is read; the ones behind it wait.
  it("hides every shot but the current one, and every pair but the top, from assistive technology", () => {
    render(<AuditStory onRunning={vi.fn()} />);
    expect(screen.queryByRole("button", { name: "Merge" })).toBeNull();
    const shots = document.querySelectorAll<HTMLElement>(".audit-shot");
    expect(shots).toHaveLength(4);
    const active = [...shots].filter((shot) => shot.dataset.active === "true");
    expect(active).toHaveLength(1);
    for (const shot of shots) {
      if (shot.dataset.active === "true") continue;
      expect(shot).toHaveAttribute("aria-hidden", "true");
      expect(shot).toHaveAttribute("inert");
    }
    const rail = screen.getByRole("list", { name: "The audit, step by step" });
    expect(within(rail).getByRole("button", { name: "Step 1: The gray zone" })).toHaveAttribute(
      "aria-current",
      "step",
    );

    fireEvent.click(within(rail).getByRole("button", { name: "Step 2: Your calls" }));
    const cards = [...document.querySelectorAll<HTMLElement>(".audit-stack-card")];
    expect(cards.map((card) => card.getAttribute("aria-hidden"))).toEqual([
      "false",
      "true",
      "true",
    ]);
  });
});
