import { describe, expect, it } from "vitest";

import { railSummary, stationLabel, stations, tryDuration } from "@/lib/domain/pipeline";
import type { TaskRow } from "@/lib/query/hooks";

/** One live try of one task, settled unless the test says otherwise. */
function task(taskId: string, state: string, extra: Partial<TaskRow> = {}): TaskRow {
  return {
    id: `job-${taskId}-1`,
    task_id: taskId,
    kind: "pod",
    state,
    try_number: 1,
    live: true,
    archived_reason: null,
    error_class: null,
    error_detail: null,
    resource_class: "M",
    launches: state === "none" ? 0 : 1,
    max_tries: 3,
    started_at: state === "none" ? null : "2026-11-28T10:00:00Z",
    finished_at: state === "succeeded" ? "2026-11-28T10:00:05Z" : null,
    ...extra,
  };
}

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

describe("stationLabel", () => {
  it("names a step in plain words where the step guide describes it", () => {
    expect(stationLabel("init")).toBe("Plan");
    expect(stationLabel("reconcile")).toBe("Cluster");
    expect(stationLabel("reconcile_schema")).toBe("Check schema");
  });

  it("humanises a task id it does not describe, rather than inventing a name", () => {
    expect(stationLabel("purge_dataset")).toBe("Purge dataset");
  });
});

describe("tryDuration", () => {
  it("reads the ledger's own stamps", () => {
    expect(tryDuration(task("init", "succeeded"))).toBe("5s");
    expect(
      tryDuration({ started_at: "2026-11-28T10:00:00Z", finished_at: "2026-11-28T10:02:05Z" }),
    ).toBe("2m 05s");
  });

  it("says nothing for a try that has not finished, or stamps that disagree", () => {
    expect(tryDuration(task("match", "running"))).toBeNull();
    expect(
      tryDuration({ started_at: "2026-11-28T10:00:05Z", finished_at: "2026-11-28T10:00:00Z" }),
    ).toBeNull();
  });
});

describe("stations", () => {
  it("is one station per live try, in the order the ledger serves them", () => {
    const list = stations([
      task("init", "succeeded"),
      task("ingest", "failed", { live: false, try_number: 1 }),
      task("ingest", "running", { id: "job-ingest-2", try_number: 2 }),
      task("standardize", "none"),
    ]);
    expect(list.map((station) => station.id)).toEqual(["init", "ingest", "standardize"]);
  });

  it("gives each look its words, and a done station its real duration", () => {
    const list = stations([
      task("init", "succeeded"),
      task("ingest", "running"),
      task("standardize", "none"),
      task("match", "skipped"),
      task("finish", "canceled"),
    ]);
    expect(list.map((station) => [station.look, station.status])).toEqual([
      ["done", "5s"],
      ["running", "Running"],
      ["waiting", "Waiting"],
      ["skipped", "Skipped"],
      ["stopped", "Canceled"],
    ]);
  });

  it("names a retry as a later try of the same station, not a step backwards", () => {
    const [station] = stations([task("match", "up_for_retry", { try_number: 2, max_tries: 3 })]);
    expect(station?.look).toBe("running");
    expect(station?.status).toBe("Retrying, try 2 of 3");
  });

  it("says why a station failed, in words", () => {
    const list = stations([
      task("match", "failed", { error_class: "transient_io" }),
      task("reconcile", "upstream_failed"),
    ]);
    expect(list.map((station) => station.status)).toEqual([
      "Failed: transient io",
      "Did not run: an earlier step failed",
    ]);
  });

  it("shows a state it does not know as itself, on a waiting station", () => {
    const [station] = stations([task("init", "deferred")]);
    expect(station?.look).toBe("waiting");
    expect(station?.status).toBe("deferred");
  });
});

describe("railSummary", () => {
  const at = (frontier: number) =>
    stations(
      CHAIN.map((id, index) =>
        task(id, index < frontier ? "succeeded" : index === frontier ? "running" : "none"),
      ),
    );

  it("says a queued job's steps are not planned yet, rather than inventing them", () => {
    expect(railSummary([], "queued")).toBe("Queued. Its steps appear when it starts.");
    expect(railSummary([], "succeeded")).toBe("This job reports no steps.");
  });

  it("says where a running job is", () => {
    expect(railSummary(at(2), "running")).toBe("2 of 8 steps done. Standardize: running.");
  });

  it("says when every step is done", () => {
    expect(railSummary(at(8), "succeeded")).toBe("All 8 steps done.");
  });

  it("says where a failed run stopped, and why", () => {
    const list = stations([
      task("init", "succeeded"),
      task("match", "failed", { error_class: "transient_io" }),
      task("finish", "upstream_failed"),
    ]);
    expect(railSummary(list, "failed")).toBe("Stopped at match. Failed: transient io.");
  });

  it("says how far a canceled run got", () => {
    const list = stations([task("init", "succeeded"), task("ingest", "canceled")]);
    expect(railSummary(list, "canceled")).toBe("Canceled after 1 of 2 steps.");
  });
});
