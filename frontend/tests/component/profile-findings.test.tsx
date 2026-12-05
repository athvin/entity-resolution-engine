import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { ProfileFindings } from "@/components/profile/profile-findings";
import type { ProfileFindingRow } from "@/lib/query/profile";

/**
 * A finding that refuses a publish says so in words (#1612). An `error` glyph
 * alone reads the same for "will hurt matching" and "will stop the next
 * publish", and only the second is a refusal.
 */
const repeatedKey: ProfileFindingRow = {
  code: "P013",
  severity: "error",
  column_name: "AccountId",
  message:
    "`AccountId` is source `crm`'s record key, but 37 key values each appear on more than one row (84 of 1000 rows in its latest delivery).",
  detail: { duplicated_keys: 37 },
  blocking: true,
};

const placeholders: ProfileFindingRow = {
  code: "P004",
  severity: "error",
  column_name: "email",
  message: "`email` holds placeholder values.",
  detail: null,
  blocking: false,
};

describe("ProfileFindings", () => {
  it("marks a blocking finding as one that stops publishing", () => {
    render(<ProfileFindings findings={[repeatedKey, placeholders]} />);
    expect(screen.getByTestId("finding-P013-blocks")).toHaveTextContent("blocks publishing");
    expect(screen.getByTestId("finding-P013")).toHaveTextContent("37 key values");
  });

  it("leaves an advisory error unmarked, even at the same severity", () => {
    render(<ProfileFindings findings={[placeholders]} />);
    expect(screen.getByTestId("finding-P004")).toBeInTheDocument();
    expect(screen.queryByTestId("finding-P004-blocks")).toBeNull();
  });

  it("treats a finding from an older backend, with no flag, as advisory", () => {
    const legacy: ProfileFindingRow = { ...repeatedKey };
    delete legacy.blocking;
    render(<ProfileFindings findings={[legacy]} />);
    expect(screen.queryByTestId("finding-P013-blocks")).toBeNull();
  });
});
