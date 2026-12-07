import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { TrainingCard } from "@/components/runs/training-card";
import type { TrainingFacts } from "@/lib/domain/task-facts";

const BASE: TrainingFacts = {
  labelsUsed: 0,
  sessions: 2,
  converged: true,
  maxIterations: 9,
  notConverged: [],
  levelsDefaulted: [],
  fullAgreementBits: null,
  bitsPerField: [],
  scaleDiverges: null,
  convergence: [],
};

describe("TrainingCard: how each session settled (#1526)", () => {
  it("draws one sparkline per session, oldest step on the left, and says where it went", () => {
    render(
      <TrainingCard
        org="acme"
        ds="default"
        training={{
          ...BASE,
          convergence: [
            { rule: "l.email = r.email", changes: [0.2, 0.01, 0.0000042] },
            { rule: "l.phone = r.phone", changes: [0.1] },
          ],
        }}
      />,
    );
    const first = screen.getByTestId("training-trace-0");
    expect(first).toHaveTextContent("l.email = r.email");
    expect(first).toHaveTextContent("3 steps, from 0.2 to 4.2e-6");
    // Scaled from zero: the first, largest change is the full-height bar.
    const bars = screen.getByTestId("training-trace-0-line").children;
    expect(bars).toHaveLength(3);
    expect((bars[0] as HTMLElement).style.getPropertyValue("--bar-h")).toBe("100%");
    expect(screen.getByTestId("training-trace-0-line")).toHaveAttribute(
      "aria-label",
      "Largest parameter change per step for l.email = r.email: 3 steps, from 0.2 to 4.2e-6",
    );
    expect(screen.getByTestId("training-trace-1")).toHaveTextContent("1 step, from 0.1 to 0.1");
  });

  it("has no section for a report from before the traces were recorded", () => {
    render(<TrainingCard org="acme" ds="default" training={BASE} />);
    expect(screen.queryByTestId("training-traces")).toBeNull();
    expect(screen.getByTestId("training-convergence")).toHaveTextContent("Converged.");
  });
});
