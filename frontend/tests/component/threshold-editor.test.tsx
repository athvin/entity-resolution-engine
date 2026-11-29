import { render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { ThresholdEditor } from "@/components/config/threshold-editor";

const PUBLISHED = { review_low: 0.6, auto_merge: 0.95 };
const SAMPLE = [0.55, 0.6, 0.62, 0.8, 0.94, 0.95, 0.96, 0.97, 0.99];

function editor(props: Partial<Parameters<typeof ThresholdEditor>[0]> = {}) {
  return render(
    <ThresholdEditor
      probabilities={SAMPLE}
      value={PUBLISHED}
      published={PUBLISHED}
      onChange={() => undefined}
      disabled={false}
      {...props}
    />,
  );
}

const band = (name: "apart" | "decide" | "join") => screen.getByTestId(`band-count-${name}`);

describe("ThresholdEditor", () => {
  it("counts each band and says it is as published while nothing has moved", () => {
    editor();
    expect(band("apart")).toHaveTextContent("stays apart1 pairas published");
    expect(band("decide")).toHaveTextContent("you decide4 pairsas published");
    expect(band("join")).toHaveTextContent("joins4 pairsas published");
    expect(screen.getByTestId("band-estimate")).toHaveTextContent(
      "Counted from the 9 recently scored pairs. A moved threshold leaves a dashed line where it is published.",
    );
  });

  it("gives each band its consequence against the published thresholds", () => {
    editor({ value: { ...PUBLISHED, auto_merge: 0.97 } });
    expect(within(band("apart")).getByText("as published")).toBeInTheDocument();
    expect(within(band("decide")).getByText("6 pairs")).toBeInTheDocument();
    expect(within(band("decide")).getByText("≈2 more than published")).toBeInTheDocument();
    expect(within(band("join")).getByText("2 pairs")).toBeInTheDocument();
    expect(within(band("join")).getByText("≈2 fewer than published")).toBeInTheDocument();
  });

  it("leaves a dashed line where a moved threshold is published, and only then", () => {
    const { container, rerender } = editor();
    // Untouched: the draft's two solid lines, and nothing under them.
    expect(screen.getByTestId("published-thresholds").querySelectorAll("line")).toHaveLength(0);
    expect(container.querySelectorAll("svg > line")).toHaveLength(2);

    rerender(
      <ThresholdEditor
        probabilities={SAMPLE}
        value={{ ...PUBLISHED, auto_merge: 0.97 }}
        published={PUBLISHED}
        onChange={() => undefined}
        disabled={false}
      />,
    );
    const marker = screen.getByTestId("published-auto_merge");
    expect(marker).toHaveAttribute("stroke-dasharray");
    expect(screen.queryByTestId("published-review_low")).toBeNull();
  });

  it("claims no counts while the sample is still loading", () => {
    editor({ probabilities: [], pending: true });
    for (const name of ["apart", "decide", "join"] as const) {
      expect(band(name)).toHaveTextContent("—");
      expect(band(name)).not.toHaveTextContent("published");
    }
    expect(screen.getByTestId("band-estimate")).toHaveTextContent("Estimating from recent scores…");
    expect(screen.getByTestId("band-estimate")).not.toHaveTextContent("recently scored pairs");
  });

  it("says an empty sample is empty rather than estimating from it", () => {
    editor({ probabilities: [] });
    expect(band("decide")).toHaveTextContent("0 pairs");
    expect(screen.getByTestId("band-estimate")).toHaveTextContent(
      "No recently scored pairs yet — the counts fill in after the first run.",
    );
  });

  it("compares with nothing when the active config publishes no thresholds", () => {
    editor({ published: null });
    expect(screen.queryByTestId("published-thresholds")).toBeNull();
    expect(band("decide")).not.toHaveTextContent("published");
    expect(screen.getByTestId("band-estimate")).not.toHaveTextContent("dashed line");
  });

  it("does not animate: the sliders are direct manipulation", () => {
    const { container } = editor({ value: { ...PUBLISHED, auto_merge: 0.97 } });
    expect(container.innerHTML).not.toMatch(/animate-|transition/);
  });
});
