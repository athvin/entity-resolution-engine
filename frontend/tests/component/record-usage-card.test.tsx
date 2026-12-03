import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { RecordUsageBody } from "@/components/settings/record-usage-card";
import type { RecordUsage } from "@/lib/query/record-usage";

function usage(records: number, allowance: number | null): RecordUsage {
  const limit = allowance === null ? null : allowance + Math.ceil(allowance / 10);
  return {
    unit: "records",
    records,
    allowance,
    remaining: allowance === null ? null : Math.max(0, allowance - records),
    over_allowance: allowance !== null && records > allowance,
    limit,
    at_limit: limit !== null && records >= limit,
    datasets: [
      { name: "default", records: records - 100, snapshot: 3 },
      { name: "contacts", records: 100, snapshot: 3 },
    ],
  };
}

const standing = () => screen.getByTestId("record-usage-standing");

describe("RecordUsageBody (#1522)", () => {
  it("says an unlimited org is never refused, and draws no bar", () => {
    render(<RecordUsageBody usage={usage(812, null)} />);
    expect(standing()).toHaveAttribute("data-standing", "unlimited");
    expect(standing()).toHaveTextContent("never refused");
    expect(screen.queryByTestId("record-usage-bar")).toBeNull();
  });

  it("counts what is left inside the allowance", () => {
    render(<RecordUsageBody usage={usage(800, 1_000)} />);
    expect(standing()).toHaveAttribute("data-standing", "within");
    expect(standing()).toHaveTextContent("200 records left in your allowance.");
  });

  it("says an org over its allowance is still accepted, up to the limit", () => {
    render(<RecordUsageBody usage={usage(1_050, 1_000)} />);
    expect(standing()).toHaveAttribute("data-standing", "over");
    expect(standing()).toHaveTextContent("Over your allowance by 50 records");
    expect(standing()).toHaveTextContent("accepted up to 1,100");
    expect(standing()).toHaveAttribute("role", "status");
  });

  it("says new records are refused once the buffer is used, and that reads carry on", () => {
    render(<RecordUsageBody usage={usage(1_100, 1_000)} />);
    expect(standing()).toHaveAttribute("data-standing", "refusing");
    expect(standing()).toHaveTextContent("New records are refused");
    expect(standing()).toHaveTextContent("reads, reviews and exports carry on");
  });

  it("lists each dataset's share when there is more than one", () => {
    render(<RecordUsageBody usage={usage(812, null)} />);
    expect(screen.getByText("contacts")).toBeInTheDocument();
  });
});
