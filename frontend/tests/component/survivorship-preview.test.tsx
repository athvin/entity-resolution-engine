import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { SurvivorshipPreviewPanel } from "@/components/config/survivorship-preview";
import type { SurvivorshipPreview } from "@/lib/query/survivorship-preview";

/**
 * The preview beside the survivorship rules (#1616): what changes is said in
 * words as well as weight, a value that stays while its source moves is called
 * out, and the empty and failed states say what they mean.
 */
function preview(overrides: Partial<SurvivorshipPreview> = {}): SurvivorshipPreview {
  return {
    snapshot: 7,
    sampled: 1,
    changed_entities: 1,
    changed_fields: 1,
    entities: [
      {
        entity_id: "ent_1",
        members: 3,
        changed: true,
        fields: [
          {
            column: "given_name",
            attribute: "given_name",
            current_value: "Bob",
            proposed_value: "Robert",
            current_source: "crm",
            proposed_source: "billing",
            current_rule: "source_priority",
            proposed_rule: "longest",
            changed: true,
          },
          {
            column: "email",
            attribute: "email",
            current_value: "bob@example.com",
            proposed_value: "bob@example.com",
            current_source: "crm",
            proposed_source: "webforms",
            current_rule: "validated",
            proposed_rule: "source_priority",
            changed: false,
          },
          {
            column: "birth_date",
            attribute: "birth_date",
            current_value: null,
            proposed_value: null,
            current_source: null,
            proposed_source: null,
            current_rule: null,
            proposed_rule: null,
            changed: false,
          },
        ],
      },
    ],
    ...overrides,
  };
}

describe("SurvivorshipPreviewPanel", () => {
  it("says what changes, from what to what, and which rule decided it", () => {
    render(<SurvivorshipPreviewPanel preview={preview()} pending={false} failure={null} />);
    const row = screen.getByTestId("preview-field-ent_1-given_name");
    expect(row).toHaveAttribute("data-changed", "true");
    expect(row).toHaveTextContent("Bob");
    expect(row).toHaveTextContent("Robert");
    expect(row).toHaveTextContent("changes");
    expect(row).toHaveTextContent("billing · longest");
    expect(screen.getByTestId("survivorship-preview-summary")).toHaveTextContent(
      "change 1 field in 1 of 1",
    );
  });

  it("calls out a value that stays while its winning source moves", () => {
    render(<SurvivorshipPreviewPanel preview={preview()} pending={false} failure={null} />);
    const row = screen.getByTestId("preview-field-ent_1-email");
    expect(row).toHaveAttribute("data-changed", "false");
    expect(row).toHaveTextContent("source moves");
  });

  it("leaves out a field empty under both configs", () => {
    render(<SurvivorshipPreviewPanel preview={preview()} pending={false} failure={null} />);
    expect(screen.queryByTestId("preview-field-ent_1-birth_date")).toBeNull();
  });

  it("says when the edits change nothing", () => {
    render(
      <SurvivorshipPreviewPanel
        preview={preview({ changed_entities: 0, changed_fields: 0 })}
        pending={false}
        failure={null}
      />,
    );
    expect(screen.getByTestId("survivorship-preview-summary")).toHaveTextContent(
      "change no golden value",
    );
  });

  it("explains an empty sample and shows a failure as one", () => {
    const { unmount } = render(
      <SurvivorshipPreviewPanel
        preview={preview({ entities: [], sampled: 0, changed_entities: 0, changed_fields: 0 })}
        pending={false}
        failure={null}
      />,
    );
    expect(screen.getByTestId("survivorship-preview-empty")).toHaveTextContent(
      "more than one record",
    );
    unmount();
    render(<SurvivorshipPreviewPanel preview={undefined} pending={false} failure="unknown rule" />);
    expect(screen.getByRole("alert")).toHaveTextContent("unknown rule");
  });
});
