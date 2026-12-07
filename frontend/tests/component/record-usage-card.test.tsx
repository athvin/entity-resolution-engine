import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { RecordUsageBody } from "@/components/settings/record-usage-card";
import type { RecordUsage } from "@/lib/query/record-usage";

function usage(
  records: number,
  allowance: number | null,
  plan: RecordUsage["plan"] = null,
): RecordUsage {
  // The free plan has no buffer: its limit is its allowance (#1619).
  const limit =
    allowance === null ? null : plan === "free" ? allowance : allowance + Math.ceil(allowance / 10);
  return {
    unit: "records",
    records,
    plan,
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

describe("the tour's sample (#1787)", () => {
  it("names the sample dataset and says how many of its records are not counted", () => {
    const withSample: RecordUsage = {
      ...usage(30, 200, "free"),
      exempt: 198,
      datasets: [
        { name: "default", records: 30, snapshot: 3 },
        { name: "meridian-sample", records: 198, sample: true, snapshot: 3 },
      ],
    };
    render(<RecordUsageBody usage={withSample} />);
    expect(screen.getByText("meridian-sample").parentElement).toHaveTextContent(
      "meridian-sample · sample",
    );
    expect(screen.getByTestId("record-usage-exempt")).toHaveTextContent(
      "198 records from the tour's sample don't count toward this total.",
    );
  });

  it("says nothing about a sample when there is none", () => {
    render(<RecordUsageBody usage={usage(30, 200, "free")} />);
    expect(screen.queryByTestId("record-usage-exempt")).toBeNull();
  });
});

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

  it("names the free plan, counts what is left on it, and says how to upgrade", () => {
    render(<RecordUsageBody usage={usage(120, 200, "free")} />);
    expect(screen.getByTestId("record-usage-plan")).toHaveTextContent("Free plan — 200 records");
    expect(standing()).toHaveAttribute("data-standing", "within");
    expect(standing()).toHaveTextContent("80 records left on the free plan.");
    expect(screen.getByText("limit 200")).toBeInTheDocument();
    expect(screen.queryByText(/buffer/)).toBeNull();
    const upgrade = screen.getByTestId("record-usage-upgrade");
    expect(upgrade).toHaveTextContent("Need more than 200 records? Contact sales@dupezero.com");
    expect(screen.getByRole("link", { name: "sales@dupezero.com" })).toHaveAttribute(
      "href",
      "mailto:sales@dupezero.com",
    );
  });

  it("refuses at exactly 200 on the free plan, with no buffer and reads carrying on", () => {
    render(<RecordUsageBody usage={usage(200, 200, "free")} />);
    expect(standing()).toHaveAttribute("data-standing", "refusing");
    expect(standing()).toHaveTextContent("All 200 records on the free plan are used.");
    expect(standing()).toHaveTextContent("reads, reviews and exports carry on");
    expect(standing()).not.toHaveTextContent("buffer");
  });

  it("does not name a plan for an operator-set allowance", () => {
    render(<RecordUsageBody usage={usage(800, 1_000)} />);
    expect(screen.queryByTestId("record-usage-plan")).toBeNull();
    expect(screen.queryByTestId("record-usage-upgrade")).toBeNull();
  });

  it("lists each dataset's share when there is more than one", () => {
    render(<RecordUsageBody usage={usage(812, null)} />);
    expect(screen.getByText("contacts")).toBeInTheDocument();
  });
});
