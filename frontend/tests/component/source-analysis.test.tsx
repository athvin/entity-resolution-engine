import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { AnalysisNotes, AnalysisProposal, ruleText } from "@/components/sources/source-analysis";
import type { SourceAnalysis } from "@/lib/query/source-analysis";

/**
 * A source analysis as the wizard and the sources page show it (#1614).
 *
 * The statements that matter: where the proposal came from is always said —
 * the model, or why not; a grain warning names the columns that show it; and
 * cleanup is offered as the config's own rule, with where it goes, never
 * applied here.
 */

function analysis(over: Partial<SourceAnalysis> = {}): SourceAnalysis {
  return {
    source: "contacts",
    entity_type: "account",
    profile_run_id: "01JPROFILE",
    row_count: 24,
    ai_status: "answered",
    ai_detail: null,
    model: "claude-opus-5-5",
    record_key: [
      { column: "contact_id", confidence: 0.9, reason: "Unique on every row.", basis: "profile" },
    ],
    updated_at: [],
    mappings: [
      {
        attribute: "company_name",
        column: "company",
        confidence: 0.8,
        reason: "The column name matches the attribute.",
        basis: "profile",
      },
    ],
    cleanup: [
      { attribute: "phone", rule: { op: "strip", chars: "()- " }, reason: "Punctuation varies." },
    ],
    grain: [
      {
        code: "finer_grain",
        message: "Source `contacts` looks finer than one row per account.",
        evidence: ["company", "first_name", "last_name"],
        confidence: 0.9,
        basis: "profile",
      },
    ],
    findings: [],
    ...over,
  };
}

describe("a source analysis", () => {
  it("says the model read it, and that the model saw no data", () => {
    render(<AnalysisProposal analysis={analysis()} />);
    expect(screen.getByTestId("analysis-source")).toHaveTextContent("claude-opus-5-5");
    expect(screen.getByTestId("analysis-source")).toHaveTextContent("never your data");
  });

  it("says why there is no model reading when there is none", () => {
    render(
      <AnalysisProposal
        analysis={analysis({
          ai_status: "off",
          model: null,
          ai_detail:
            "AI is switched off for this organization, so this proposal comes from the source's statistics and column names alone.",
        })}
      />,
    );
    expect(screen.getByTestId("analysis-source")).toHaveTextContent("switched off");
  });

  it("names the key with how sure it is, and says when it has no candidate", () => {
    render(<AnalysisProposal analysis={analysis()} />);
    expect(screen.getByText("contact_id")).toBeInTheDocument();
    expect(screen.getByText("90% sure")).toBeInTheDocument();
    expect(screen.getByText("No confident candidate.")).toBeInTheDocument();
    expect(screen.getByTestId("analysis-mappings")).toHaveTextContent("company_name");
  });

  it("raises the grain warning with the columns that show it, as a note", () => {
    render(<AnalysisNotes analysis={analysis()} />);
    const warning = screen.getByTestId("analysis-grain-finer_grain");
    expect(warning).toHaveAttribute("role", "note");
    expect(warning).toHaveTextContent("looks finer than one row per account");
    expect(warning).toHaveTextContent("first_name");
    expect(warning).toHaveTextContent("last_name");
  });

  it("offers cleanup as the config's rule and says where it goes", () => {
    render(<AnalysisNotes analysis={analysis()} />);
    const cleanup = screen.getByTestId("analysis-cleanup");
    expect(cleanup).toHaveTextContent('strip "()- "');
    expect(cleanup).toHaveTextContent("transform builder");
    expect(ruleText({ op: "trim" })).toBe("trim");
  });

  it("links each cleanup rule to the transform builder for a delivered source", () => {
    render(
      <AnalysisNotes
        analysis={analysis()}
        builderHref={(attribute) =>
          `/acme/default/settings/config?transform_attribute=${attribute}`
        }
      />,
    );
    expect(screen.getByTestId("analysis-cleanup-try-phone")).toHaveAttribute(
      "href",
      "/acme/default/settings/config?transform_attribute=phone",
    );
    expect(screen.getByTestId("analysis-cleanup")).toHaveTextContent("before you add it");
  });

  it("says cleanup in words only for a sample, which is not a source yet", () => {
    render(<AnalysisNotes analysis={analysis({ source: null })} />);
    expect(screen.queryByTestId("analysis-cleanup-try-phone")).toBeNull();
    expect(screen.getByTestId("analysis-cleanup")).toHaveTextContent(
      "Once this source has delivered",
    );
  });

  it("shows nothing for a source that fits and needs no cleanup", () => {
    const { container } = render(<AnalysisNotes analysis={analysis({ grain: [], cleanup: [] })} />);
    expect(container).toBeEmptyDOMElement();
  });
});
