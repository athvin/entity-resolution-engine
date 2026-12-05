import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import {
  SurvivorshipSuggestions,
  type SurvivorshipSuggestionsProps,
} from "@/components/config/survivorship-suggestions";
import type { SurvivorshipSuggestion } from "@/lib/query/survivorship-suggest";

/**
 * The survivorship suggestion beside the editor (#1617).
 *
 * The statements that matter: each attribute is a diff — the chain it has and
 * the chain suggested, with the reason — accepted on its own; an accepted part
 * says it is in the draft rather than offering Accept again; the trust order
 * is a separate acceptance; and a person who cannot edit sees the suggestion
 * without the buttons.
 */

function suggestion(over: Partial<SurvivorshipSuggestion> = {}): SurvivorshipSuggestion {
  return {
    snapshot: 42,
    ai_status: "answered",
    ai_detail: null,
    model: "claude-opus-5-5",
    rules: [
      {
        attribute: "email",
        current: ["validated", "source_priority", "recency"],
        suggested: ["recency", "source_priority"],
        confidence: 0.85,
        reason: "The most recent record carries the agreed value 100% of the time.",
        basis: "profile",
      },
      {
        attribute: "phone_e164",
        current: ["recency"],
        suggested: ["source_priority", "recency"],
        confidence: 0.9,
        reason: "billing's phones agree with another source 0% of the time.",
        basis: "model",
      },
    ],
    trust: {
      order: [
        { source: "crm", rank: 1, current_rank: 1 },
        { source: "webforms", rank: 2, current_rank: 3 },
        { source: "billing", rank: 3, current_rank: 2 },
      ],
      reason: "Ordered by agreement where source trust decides.",
      basis: "profile",
    },
    ...over,
  };
}

function props(over: Partial<SurvivorshipSuggestionsProps> = {}): SurvivorshipSuggestionsProps {
  return {
    suggestion: suggestion(),
    pending: false,
    failure: null,
    editable: true,
    chains: { email: ["validated", "source_priority", "recency"], phone_e164: ["recency"] },
    ranks: { crm: 1, billing: 2, webforms: 3 },
    onAsk: vi.fn(),
    onAcceptRule: vi.fn(),
    onAcceptTrust: vi.fn(),
    ...over,
  };
}

describe("a survivorship suggestion", () => {
  it("shows each attribute as the chain it has against the chain suggested, with why", () => {
    render(<SurvivorshipSuggestions {...props()} />);
    expect(screen.getByTestId("suggest-rule-email-current")).toHaveTextContent(
      "validated › source_priority › recency",
    );
    expect(screen.getByTestId("suggest-rule-email-suggested")).toHaveTextContent(
      "recency › source_priority",
    );
    expect(screen.getByTestId("suggest-rule-email")).toHaveTextContent("85% sure");
    expect(screen.getByTestId("suggest-rule-email")).toHaveTextContent("100% of the time");
    expect(screen.getByTestId("survivorship-suggest-source")).toHaveTextContent("claude-opus-5-5");
  });

  it("accepts one attribute at a time, and the trust order on its own", () => {
    const p = props();
    render(<SurvivorshipSuggestions {...p} />);
    fireEvent.click(screen.getByTestId("suggest-rule-email-accept"));
    expect(p.onAcceptRule).toHaveBeenCalledWith("email", ["recency", "source_priority"]);
    expect(p.onAcceptTrust).not.toHaveBeenCalled();
    fireEvent.click(screen.getByTestId("suggest-trust-accept"));
    expect(p.onAcceptTrust).toHaveBeenCalledWith({ crm: 1, webforms: 2, billing: 3 });
    expect(screen.getByTestId("suggest-trust")).toHaveTextContent("(now 3)");
  });

  it("says what is already in the draft instead of offering it again", () => {
    render(
      <SurvivorshipSuggestions
        {...props({
          chains: { email: ["recency", "source_priority"], phone_e164: ["recency"] },
          ranks: { crm: 1, webforms: 2, billing: 3 },
        })}
      />,
    );
    expect(screen.getByTestId("suggest-rule-email-accepted")).toHaveTextContent("In your draft");
    expect(screen.queryByTestId("suggest-rule-email-accept")).toBeNull();
    expect(screen.getByTestId("suggest-rule-phone_e164-accept")).toBeInTheDocument();
    expect(screen.getByTestId("suggest-trust-accepted")).toBeInTheDocument();
  });

  it("shows a person who cannot edit the suggestion, without the buttons", () => {
    render(<SurvivorshipSuggestions {...props({ editable: false })} />);
    expect(screen.getByTestId("suggest-rule-email")).toBeInTheDocument();
    expect(screen.queryByTestId("suggest-rule-email-accept")).toBeNull();
    expect(screen.queryByTestId("suggest-trust-accept")).toBeNull();
  });

  it("says why there is no model reading, and when nothing should change", () => {
    render(
      <SurvivorshipSuggestions
        {...props({
          suggestion: suggestion({
            ai_status: "off",
            model: null,
            ai_detail:
              "AI is switched off for this organization, so this proposal comes from the sources' statistics alone.",
            rules: [],
            trust: null,
          }),
        })}
      />,
    );
    expect(screen.getByTestId("survivorship-suggest-source")).toHaveTextContent("switched off");
    expect(screen.getByTestId("survivorship-suggest-none")).toHaveTextContent("Nothing to change");
  });

  it("asks when the button is pressed, and says a failure in words", () => {
    const p = props({ suggestion: undefined, failure: "the suggestion could not be made" });
    render(<SurvivorshipSuggestions {...p} />);
    fireEvent.click(screen.getByTestId("survivorship-suggest"));
    expect(p.onAsk).toHaveBeenCalledTimes(1);
    expect(screen.getByRole("alert")).toHaveTextContent("could not be made");
  });
});
