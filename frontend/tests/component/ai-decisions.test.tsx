import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import { AiDecisionRow, type AiDecisionRowProps } from "@/components/review/ai-decisions";
import type { AiDecision } from "@/lib/query/ai-review";

/**
 * One AI decision as the review screen shows it (#1613).
 *
 * The statements that matter are about attribution and reversibility: that a
 * reader can tell the model decided (and which model), can read why, and —
 * with the role to — can take it back; and that an undone decision says who
 * undid it rather than offering the Undo again.
 */

function decision(over: Partial<AiDecision> = {}): AiDecision {
  return {
    id: "01jmaiadj0000000000000002",
    review_id: "01jmaidec00002",
    rec_a_key: "crm:C-0902",
    rec_b_key: "billing:B-0902",
    match_probability: 0.81,
    outcome: "decided",
    verdict: "match",
    confidence: 0.96,
    reasoning: "The email addresses are identical and the birth dates agree.",
    model: "claude-opus-5-5",
    resolution: "match",
    decided_by: "ai:claude-opus-5-5",
    overridden_by: null,
    overridden_at: null,
    created_at: "2026-12-04T03:05:00+00:00",
    ...over,
  };
}

function props(over: Partial<AiDecisionRowProps> = {}): AiDecisionRowProps {
  return {
    decision: decision(),
    canUndo: true,
    busy: false,
    failure: null,
    onUndo: vi.fn(),
    ...over,
  };
}

describe("an AI decision", () => {
  it("says the AI decided, which model, how sure, and why", () => {
    render(<AiDecisionRow {...props()} />);
    expect(screen.getByTestId("ai-decision-label")).toHaveTextContent("Decided by AI");
    expect(screen.getByTestId("ai-decision-resolution")).toHaveTextContent("same entity");
    expect(screen.getByTestId("ai-decision-confidence")).toHaveTextContent("96% sure");
    expect(screen.getByTestId("ai-decision-model")).toHaveTextContent("claude-opus-5-5");
    expect(screen.getByTestId("ai-decision-reasoning")).toHaveTextContent(
      "The email addresses are identical",
    );
    expect(screen.getByTestId("ai-decision-pair")).toHaveTextContent("crm:C-0902 · billing:B-0902");
  });

  it("reads a no_match decision in the decision buttons' words", () => {
    render(<AiDecisionRow {...props({ decision: decision({ resolution: "no_match" }) })} />);
    expect(screen.getByTestId("ai-decision-resolution")).toHaveTextContent("different entities");
  });

  it("offers Undo to a steward and calls it", () => {
    const onUndo = vi.fn();
    render(<AiDecisionRow {...props({ onUndo })} />);
    fireEvent.click(screen.getByTestId("ai-decision-undo"));
    expect(onUndo).toHaveBeenCalledOnce();
  });

  it("offers no Undo without the role", () => {
    render(<AiDecisionRow {...props({ canUndo: false })} />);
    expect(screen.queryByTestId("ai-decision-undo")).toBeNull();
  });

  it("disables Undo while it runs, and says why it failed", () => {
    render(<AiDecisionRow {...props({ busy: true, failure: "the org is suspended" })} />);
    expect(screen.getByTestId("ai-decision-undo")).toBeDisabled();
    expect(screen.getByTestId("ai-decision-undo")).toHaveTextContent("Undoing…");
    expect(screen.getByRole("alert")).toHaveTextContent("the org is suspended");
  });

  it("says who undid an undone decision instead of offering Undo again", () => {
    render(
      <AiDecisionRow
        {...props({
          decision: decision({
            overridden_by: "user:steward@acme.dev",
            overridden_at: "2026-12-04T09:12:00+00:00",
          }),
        })}
      />,
    );
    expect(screen.getByTestId("ai-decision-undone")).toHaveTextContent(
      "Undone by user:steward@acme.dev — back in the queue",
    );
    expect(screen.queryByTestId("ai-decision-undo")).toBeNull();
  });
});
