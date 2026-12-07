import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { CompactRail, PipelineRail } from "@/components/runs/pipeline-rail";
import type { TaskRow } from "@/lib/query/hooks";

const CHAIN = [
  "init",
  "ingest",
  "standardize",
  "match",
  "reconcile",
  "golden",
  "assemble",
  "finish",
];

/** The ledger of an eight-task run whose first `frontier` tasks are done. */
function ledger(frontier: number, at: "running" | "failed" = "running"): TaskRow[] {
  return CHAIN.map((taskId, index) => {
    const state = index < frontier ? "succeeded" : index === frontier ? at : "none";
    return {
      id: `job-${taskId}-1`,
      task_id: taskId,
      kind: "pod",
      state,
      try_number: 1,
      live: true,
      archived_reason: null,
      error_class: state === "failed" ? "transient_io" : null,
      error_detail: null,
      resource_class: "M",
      launches: state === "none" ? 0 : 1,
      max_tries: 3,
      started_at: state === "none" ? null : "2026-11-28T10:00:00Z",
      finished_at: state === "succeeded" ? "2026-11-28T10:00:05Z" : null,
    };
  });
}

const mark = (id: string) => screen.getByTestId(`rail-mark-${id}`);

/**
 * The classes that mean "this changed": the mark, the connector's fill and the
 * summary line. The running station's `Working` dots are not among them: they
 * are the house's activity indicator, always on while a step runs, not motion
 * a change caused.
 */
const CHANGE_MOTION =
  '[class*="animate-mark-in"], [class*="animate-rail-fill"], [class*="animate-rise-in"]';

describe("PipelineRail", () => {
  it("draws where the run is, at rest: the first render moves nothing", () => {
    const { container } = render(<PipelineRail tasks={ledger(2)} jobState="running" />);
    expect(container.querySelector(CHANGE_MOTION)).toBeNull();
    expect(mark("ingest").dataset.look).toBe("done");
    expect(mark("standardize").dataset.look).toBe("running");
    expect(mark("match").dataset.look).toBe("waiting");
    expect(screen.getByTestId("rail-summary")).toHaveTextContent(
      "2 of 8 steps done. Standardize: running.",
    );
  });

  it("marks a station, fills its connector and moves the summary when a poll shows it finished", () => {
    const { rerender } = render(<PipelineRail tasks={ledger(2)} jobState="running" />);
    rerender(<PipelineRail tasks={ledger(3)} jobState="running" />);
    expect(mark("standardize").className).toContain("animate-mark-in");
    expect(mark("match").className).toContain("animate-mark-in");
    // Stations the poll did not change stay still.
    expect(mark("ingest").className).not.toContain("animate-mark-in");
    const fill = screen
      .getByTestId("rail-station-standardize")
      .querySelector('[class*="animate-rail-fill"]');
    expect(fill).not.toBeNull();
    expect(screen.getByTestId("rail-summary").className).toContain("animate-rise-in");
  });

  it("says a failure with weight and words, not motion", () => {
    const { rerender } = render(<PipelineRail tasks={ledger(3)} jobState="running" />);
    rerender(<PipelineRail tasks={ledger(3, "failed")} jobState="failed" />);
    expect(mark("match").dataset.look).toBe("failed");
    expect(mark("match").className).not.toContain("animate-mark-in");
    expect(screen.getByTestId("rail-summary")).toHaveTextContent(
      "Stopped at match. Failed: transient io.",
    );
  });

  it("draws no stations for a queued job, and says why", () => {
    render(<PipelineRail tasks={[]} jobState="queued" />);
    expect(screen.queryByRole("list", { name: "Run steps" })).toBeNull();
    expect(screen.getByTestId("rail-summary")).toHaveTextContent(
      "Queued. Its steps appear when it starts.",
    );
  });
});

describe("CompactRail", () => {
  it("is one mark per task and the same summary, still on first render", () => {
    const { container } = render(<CompactRail tasks={ledger(6)} jobState="running" />);
    expect(container.querySelector(CHANGE_MOTION)).toBeNull();
    expect(screen.getByTestId("rail-summary")).toHaveTextContent(
      "6 of 8 steps done. Publish: running.",
    );
  });
});

/** The same ledger, with what `finish` counted on its row once it has finished. */
function withChanges(rows: TaskRow[]): TaskRow[] {
  return rows.map((row) =>
    row.task_id === "finish" && row.state === "succeeded"
      ? {
          ...row,
          facts: {
            entityChanges: [
              { kind: "created", n: 12 },
              { kind: "merged", n: 3 },
            ],
          },
        }
      : row.task_id === "ingest" && row.state === "succeeded"
        ? { ...row, facts: { deliveries: 3 } }
        : row,
  );
}

describe("PipelineRail's results", () => {
  it("shows what each finished step reported, at rest on first render", () => {
    const { container } = render(
      <PipelineRail tasks={withChanges(ledger(8))} jobState="succeeded" autoMergedPairs={2341} />,
    );
    expect(container.querySelector(CHANGE_MOTION)).toBeNull();
    expect(screen.getByTestId("rail-result-ingest")).toHaveTextContent("3 deliveries");
    expect(screen.getByTestId("rail-result-match")).toHaveTextContent("2,341 to merge");
    // `finish` counted it, and the clustering step made it.
    expect(screen.getByTestId("rail-result-reconcile")).toHaveTextContent("12 new · 3 merged");
  });

  it("lets a result rise in only when a poll is seen to bring it", () => {
    const { rerender } = render(<PipelineRail tasks={withChanges(ledger(1))} jobState="running" />);
    expect(screen.getByTestId("rail-result-ingest").className).not.toContain("animate-rise-in");
    rerender(<PipelineRail tasks={withChanges(ledger(2))} jobState="running" />);
    expect(screen.getByTestId("rail-result-ingest")).toHaveTextContent("3 deliveries");
    expect(screen.getByTestId("rail-result-ingest").className).toContain("animate-rise-in");
  });

  it("reserves each result line's box before it has words, so nothing below moves", () => {
    render(<PipelineRail tasks={ledger(2)} jobState="running" />);
    // A non-breaking space holds the line's height while it waits.
    expect(screen.getByTestId("rail-result-match").textContent).toBe(" ");
  });

  it("makes each station a button that opens its panel when selectable", () => {
    const opened: (string | null)[] = [];
    render(
      <PipelineRail
        tasks={ledger(3)}
        jobState="running"
        selected="match"
        onSelect={(id) => opened.push(id)}
      />,
    );
    const match = screen.getByTestId("rail-open-match");
    expect(match).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByTestId("rail-open-ingest")).toHaveAttribute("aria-expanded", "false");
    screen.getByTestId("rail-open-ingest").click();
    match.click();
    expect(opened).toEqual(["ingest", null]);
  });
});
