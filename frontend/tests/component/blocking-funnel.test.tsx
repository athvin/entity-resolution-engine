import { fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import type { ScoreBucket } from "@/lib/domain/distributions";

const estimate = vi.hoisted(() => {
  const state: { current: Record<string, unknown>; enabled: boolean } = {
    current: { data: undefined, isPending: true, isError: false, error: null },
    enabled: false,
  };
  return state;
});
vi.mock("@/lib/query/blocking", () => ({
  useBlockingEstimate: (_org: string, _ds: string, enabled: boolean) => {
    estimate.enabled = enabled;
    return estimate.current;
  },
}));

const { BlockingFunnel } = await import("@/components/config/blocking-funnel");

const HISTOGRAM: ScoreBucket[] = Array.from({ length: 100 }, (_, i) => ({
  lower: i / 100,
  upper: (i + 1) / 100,
  pairs: i === 70 ? 60 : i === 97 ? 240 : 0,
}));

const ESTIMATE = {
  total_possible_pairs: 319_600,
  candidate_pairs: 1_200,
  per_rule: [
    {
      blocking_rule: "l.email = r.email",
      match_key: 0,
      marginal_pairs: 900,
      cumulative_pairs: 900,
      has_block_breakdown: true,
    },
    {
      blocking_rule: "l.phone_e164 = r.phone_e164",
      match_key: 1,
      marginal_pairs: 300,
      cumulative_pairs: 1_200,
      has_block_breakdown: true,
    },
  ],
  largest_blocks: [],
};

function funnel() {
  return render(
    <BlockingFunnel
      org="acme"
      ds="default"
      histogram={HISTOGRAM}
      thresholds={{ review_low: 0.6, auto_merge: 0.95 }}
    />,
  );
}

describe("BlockingFunnel (#1523)", () => {
  beforeEach(() => {
    estimate.current = { data: undefined, isPending: true, isError: false, error: null };
    estimate.enabled = false;
  });

  it("counts nothing until asked: the estimate opens the lake", () => {
    funnel();
    expect(estimate.enabled).toBe(false);
    expect(screen.getByTestId("blocking-funnel-estimate")).toHaveTextContent(
      "What these rules cost",
    );
  });

  it("reads top to bottom, each step a cut of the one above", () => {
    estimate.current = { data: ESTIMATE, isPending: false, isError: false, error: null };
    funnel();
    fireEvent.click(screen.getByTestId("blocking-funnel-estimate"));
    expect(estimate.enabled).toBe(true);
    expect(screen.getByTestId("blocking-funnel-possible")).toHaveTextContent("319,600");
    expect(screen.getByTestId("blocking-funnel-compared")).toHaveTextContent("1,200");
    expect(screen.getByTestId("blocking-funnel-compared")).toHaveTextContent("1 in 266");
    expect(screen.getByTestId("blocking-funnel-kept")).toHaveTextContent(
      "300" + "25.0% of the step above",
    );
    expect(screen.getByTestId("blocking-funnel-joined")).toHaveTextContent(
      "Joined without asking, at 0.95 or above",
    );
    expect(screen.getByTestId("blocking-funnel-joined")).toHaveTextContent(
      "24080.0% of the step above",
    );
    expect(screen.getByTestId("blocking-funnel-rules")).toHaveTextContent("adds 300");
  });

  it("says why there is no estimate when the server cannot make one", async () => {
    const { BffRequestError } = await import("@/lib/api/client");
    estimate.current = {
      data: undefined,
      isPending: false,
      isError: true,
      error: new BffRequestError(
        {
          code: "conflict",
          message: "no model yet (ER_MODEL_PATH); publish or compile one first",
        },
        409,
      ),
    };
    funnel();
    fireEvent.click(screen.getByTestId("blocking-funnel-estimate"));
    expect(screen.getByTestId("blocking-funnel-unavailable")).toHaveTextContent("no model yet");
  });
});
