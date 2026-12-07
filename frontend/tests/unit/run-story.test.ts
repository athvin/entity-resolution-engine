import { describe, expect, it } from "vitest";

import { nextBoundary, replayAt, replayPlan } from "@/lib/domain/run-replay";
import {
  entityChangeLine,
  isDescribed,
  ledgerNotes,
  spanWords,
  stepGuide,
  stepResult,
} from "@/lib/domain/run-steps";
import { narrowLedger, narrowTask, parseFieldBits, taskFacts } from "@/lib/domain/task-facts";
import type { TaskRow } from "@/lib/query/hooks";

/** A raw ledger row as er-server serves it (`TaskInstanceWire`), trimmed. */
function wire(taskId: string, extra: Record<string, unknown> = {}): Record<string, unknown> {
  return {
    id: `job-${taskId}-1`,
    org_id: "acme",
    job_id: "job",
    task_id: taskId,
    seq: 0,
    try_number: 1,
    live: true,
    archived_reason: null,
    kind: "pod",
    state: "succeeded",
    resource_class: "M",
    escalated_from: null,
    max_tries: 3,
    launches: 1,
    input: { params: { secret: "work order" } },
    output: null,
    outcome: "done",
    termination_reason: null,
    error_class: null,
    error_detail: null,
    pod_name: "er-t-abc-l1",
    node_name: "ip-10-0-0-1",
    image_digest: "sha256:abc",
    trace_context: "00-abc-def-01",
    counters: null,
    scheduled_at: "2026-11-28T10:00:00Z",
    queued_at: "2026-11-28T10:00:00Z",
    started_at: "2026-11-28T10:00:00Z",
    finished_at: "2026-11-28T10:00:05Z",
    ...extra,
  };
}

describe("narrowTask: the allowlist the BFF applies", () => {
  it("drops the work order, raw output and counters, and pod identity", () => {
    const narrowed = narrowTask(
      wire("drain_actions", {
        counters: { drained: 2 },
        output: {
          plan: "drained_actions",
          doc: { action_ids: ["a", "b"], actions: [{ payload: { record_key: "crm:1" } }] },
        },
      }),
    );
    expect(narrowed).not.toBeNull();
    const keys = Object.keys(narrowed ?? {});
    for (const dropped of [
      "input",
      "output",
      "counters",
      "pod_name",
      "node_name",
      "image_digest",
      "trace_context",
      "org_id",
    ]) {
      expect(keys).not.toContain(dropped);
    }
    // The steward payloads in the drained output never cross; the count does.
    expect(JSON.stringify(narrowed)).not.toContain("crm:1");
    expect(narrowed?.facts).toEqual({ drained: 2 });
  });

  it("drops a row without the identity the page keys on", () => {
    expect(narrowTask({ state: "running" })).toBeNull();
    expect(narrowTask("not a row")).toBeNull();
  });

  it("narrows a whole response, and answers an unexpected one with no tasks", () => {
    expect(narrowLedger({ tasks: [wire("init"), { junk: true }] }).tasks).toHaveLength(1);
    expect(narrowLedger(null)).toEqual({ tasks: [] });
  });

  it("drops a fact of the wrong type rather than coercing it", () => {
    expect(taskFacts("ingest", { deliveries: "3" }, null)).toEqual({});
    expect(taskFacts("ingest", { deliveries: -1 }, null)).toEqual({});
  });

  it("reads a fact only from the task that reports it", () => {
    // `deliveries` is init's and ingest's; on match it is not read.
    expect(taskFacts("match", { deliveries: 3, members: 2 }, null)).toEqual({ members: 2 });
  });
});

describe("taskFacts", () => {
  it("reads init's run plan out of its plan output", () => {
    const facts = taskFacts(
      "init",
      { deliveries: 2, members: 1, promoted: true },
      { plan: "run_plan", doc: { mode: "full", rebuild_reason: "operator" } },
    );
    expect(facts).toEqual({
      mode: "full",
      rebuildReason: "operator",
      promoted: true,
      deliveries: 2,
      members: 1,
    });
  });

  it("ignores an output that is not the plan it expects", () => {
    expect(taskFacts("init", {}, { edge: "landed", snapshot_end: 3, rows: 0 })).toEqual({});
  });

  it("reads finish's entity counts, with the webhook prefix removed", () => {
    expect(
      taskFacts(
        "finish",
        {},
        {
          plan: "finish_report",
          doc: {
            settled: "closed",
            entity_counts: [
              { event_type: "entity.created", n: 12 },
              { event_type: "merged", n: 3 },
              { event_type: "split", n: "x" },
            ],
          },
        },
      ).entityChanges,
    ).toEqual([
      { kind: "created", n: 12 },
      { kind: "merged", n: 3 },
    ]);
  });

  it("reads a training report, field bits included", () => {
    const facts = taskFacts(
      "train",
      {
        labels_used: 24,
        em_sessions: 2,
        em_converged: false,
        em_max_iterations: 100,
        em_not_converged: ["phone_exact"],
        levels_defaulted: ["family_name / exact (m and u)"],
        full_agreement_bits: 41.6,
        bits_per_field: ["email 22.3 bits", "nonsense"],
        assumed_scale_diverges: true,
        em_convergence: [
          { rule: "l.email = r.email", changes: [0.2, 0.01, "x", -1, 0.0004] },
          { changes: [0.1] },
          "nonsense",
        ],
      },
      null,
    );
    expect(facts.training).toEqual({
      labelsUsed: 24,
      sessions: 2,
      converged: false,
      maxIterations: 100,
      notConverged: ["phone_exact"],
      levelsDefaulted: ["family_name / exact (m and u)"],
      fullAgreementBits: 41.6,
      bitsPerField: [{ field: "email", bits: 22.3 }],
      scaleDiverges: true,
      // A trace without its rule, and a point that is not a change, are dropped.
      convergence: [{ rule: "l.email = r.email", changes: [0.2, 0.01, 0.0004] }],
    });
  });

  it("reads what each pipeline step recorded (#1526)", () => {
    expect(taskFacts("standardize", { rows: 812 }, null)).toEqual({ cleanedRecords: 812 });
    expect(
      taskFacts("match", { members: 1, pairs_stored: 40, pairs_auto_merge: 31 }, null),
    ).toEqual({ members: 1, pairsStored: 40, pairsAutoMerge: 31 });
    expect(
      taskFacts(
        "reconcile",
        {
          records: 812,
          entities: 700,
          multi_record_entities: 90,
          links: 120,
          links_cut: 4,
          never_unsatisfiable: 0,
        },
        null,
      ),
    ).toEqual({
      clustering: {
        records: 812,
        entities: 700,
        multiRecordEntities: 90,
        links: 120,
        linksCut: 4,
        neverUnsatisfiable: 0,
      },
    });
    expect(taskFacts("golden", { golden_records: 700 }, null)).toEqual({ goldenRecords: 700 });
    expect(taskFacts("assemble", { open_reviews: 6 }, null)).toEqual({ openReviews: 6 });
  });

  it("leaves out a count the engine could not take, rather than drawing it as zero", () => {
    // er-server writes `null` when a best-effort count fails.
    expect(taskFacts("standardize", { rows: null }, null)).toEqual({});
    expect(taskFacts("golden", { golden_records: null }, null)).toEqual({});
    expect(taskFacts("reconcile", { records: 3 }, null)).toEqual({});
    // A step that predates #1526 has empty counters, and reports nothing.
    expect(taskFacts("reconcile", {}, null)).toEqual({});
  });

  it("is not a training report without the counter every report carries", () => {
    expect(taskFacts("train", { labels_used: 2 }, null)).toEqual({});
  });

  it("reads the other reporting tasks", () => {
    expect(taskFacts("apply_staged", { applied: 4 }, null)).toEqual({ applied: 4 });
    expect(taskFacts("write_back_scan", { write_back: 1 }, null)).toEqual({ writeBack: 1 });
    expect(taskFacts("profile", { columns_profiled: 8, rows_read: 9, findings: 1 }, null)).toEqual({
      columnsProfiled: 8,
      rowsRead: 9,
      findings: 1,
    });
    expect(taskFacts("export", { rows: 10, bytes: 2048 }, null)).toEqual({ rows: 10, bytes: 2048 });
    expect(
      taskFacts("materialize_previews", { previews: 4, affected: 9, excluded: 1 }, null),
    ).toEqual({ previews: 4, affected: 9, excluded: 1 });
  });

  it("parses a bits line as train writes it", () => {
    expect(parseFieldBits("family_name 11.2 bits")).toEqual({ field: "family_name", bits: 11.2 });
    expect(parseFieldBits("email bits")).toBeNull();
  });
});

describe("the step guide", () => {
  it("describes the run's steps from the code, and names unknown ones honestly", () => {
    expect(stepGuide("match").does).toMatch(/blocking rules/);
    expect(stepGuide("register_model").does).toMatch(/until someone activates it/);
    expect(isDescribed("golden")).toBe(true);
    expect(stepGuide("purge_org")).toEqual({ name: "Purge org", does: "" });
  });
});

describe("stepResult", () => {
  it("says what plan decided, and why a run rebuilt", () => {
    expect(stepResult("init", { mode: "incremental", deliveries: 3 }, "done")).toEqual({
      short: "Incremental",
      long: "An incremental pass: only what the new deliveries touch is redone. It planned 3 deliveries.",
    });
    expect(
      stepResult("init", { mode: "full", rebuildReason: "std_version_bump" }, "done")?.long,
    ).toBe("A full rebuild, because the standardization rules were updated.");
    expect(stepResult("init", { mode: "full", promoted: true }, "done")?.long).toMatch(
      /promoted to a full rebuild/,
    );
  });

  it("says a step that found nothing to do did nothing, as a success", () => {
    expect(stepResult("ingest", {}, "no_op")?.short).toBe("Nothing new");
    expect(stepResult("standardize", {}, "no_op")?.short).toBe("Nothing to do");
  });

  it("gives match the run's pairs at or above auto-merge, and nothing without them", () => {
    expect(stepResult("match", {}, "done", { autoMergedPairs: 1 })?.short).toBe("1 to merge");
    expect(stepResult("match", {}, "done")).toBeNull();
  });

  it("says what standardize, golden and publish produced (#1526)", () => {
    expect(stepResult("standardize", { cleanedRecords: 812 }, "done")?.short).toBe("812 records");
    expect(stepResult("golden", { goldenRecords: 1 }, "done")).toEqual({
      short: "1 built",
      long: "Built 1 golden record, one per entity, each value chosen by your survivorship rules.",
    });
    expect(stepResult("assemble", { openReviews: 6 }, "done")?.long).toBe(
      "Published the results. 6 pairs wait for a person in the review queue.",
    );
    expect(stepResult("assemble", { openReviews: 0 }, "done")?.long).toMatch(/No pair is waiting/);
  });

  it("prefers match's own counts, and says how many pairs it kept", () => {
    const line = stepResult("match", { pairsStored: 40, pairsAutoMerge: 31 }, "done", {
      autoMergedPairs: 99,
    });
    expect(line?.short).toBe("31 to merge");
    expect(line?.long).toMatch(/^It kept 40 pairs at or above your review threshold/);
  });

  it("says how cluster grouped the records, and the links it cut", () => {
    const clustering = {
      records: 812,
      entities: 700,
      multiRecordEntities: 90,
      links: 120,
      linksCut: 4,
      neverUnsatisfiable: 1,
    };
    const line = stepResult("reconcile", { clustering }, "done", {
      entityChanges: [{ kind: "created", n: 700 }],
    });
    expect(line?.short).toBe("700 new");
    expect(line?.long).toBe(
      "Grouped 812 records into 700 entities; 90 hold more than one record. 4 links were cut to keep never-match pairs apart. 1 never-match pair could only be separated through a protected record, so it is in review instead. Entities this run changed: 700 new.",
    );
    // No cut is not news; and before finish counts, the partition stands alone.
    expect(
      stepResult(
        "reconcile",
        { clustering: { ...clustering, linksCut: 0, neverUnsatisfiable: 0 } },
        "done",
      ),
    ).toEqual({
      short: "700 entities",
      long: "Grouped 812 records into 700 entities; 90 hold more than one record.",
    });
  });

  it("gives the clustering step what finish counted", () => {
    expect(
      stepResult("reconcile", {}, "done", {
        entityChanges: [
          { kind: "merged", n: 3 },
          { kind: "created", n: 12 },
        ],
      })?.short,
    ).toBe("12 new · 3 merged");
  });

  it("says whether training settled, and names the rules that did not", () => {
    const base = {
      labelsUsed: 0,
      sessions: 2,
      maxIterations: 14,
      notConverged: [],
      levelsDefaulted: [],
      fullAgreementBits: null,
      bitsPerField: [],
      scaleDiverges: null,
      convergence: [],
    };
    expect(stepResult("train", { training: { ...base, converged: true } }, "done")).toEqual({
      short: "Converged",
      long: "Every rule settled, the slowest within 14 iterations.",
    });
    const unsettled = stepResult(
      "train",
      { training: { ...base, converged: false, notConverged: ["phone_exact"] } },
      "done",
    );
    expect(unsettled?.short).toBe("1 unsettled");
    expect(unsettled?.long).toMatch(/phone_exact/);
  });

  it("phrases the other reporting steps, and is silent for a step that reports nothing", () => {
    expect(stepResult("drain_actions", { drained: 1 }, "done")?.short).toBe("1 decision");
    expect(stepResult("apply_staged", { applied: 2 }, "done")?.short).toBe("2 applied");
    expect(stepResult("write_back_scan", { writeBack: 5 }, "done")?.short).toBe("5 changed");
    expect(stepResult("export", { rows: 10, bytes: 3_500_000 }, "done")?.long).toBe(
      "Wrote 10 rows (3.3 MB).",
    );
    expect(stepResult("profile", { columnsProfiled: 2, rowsRead: 9 }, "done")?.long).toBe(
      "Profiled 2 columns over 9 rows.",
    );
    expect(stepResult("materialize_previews", { previews: 2, excluded: 1 }, "done")?.long).toBe(
      "Built 2 merge previews; 1 entity was left out by policy.",
    );
    expect(stepResult("golden", {}, "done")).toBeNull();
  });
});

describe("entityChangeLine", () => {
  it("is largest first, in words, and null when nothing changed", () => {
    expect(
      entityChangeLine([
        { kind: "member_added", n: 2 },
        { kind: "created", n: 1_204 },
        { kind: "retired", n: 0 },
      ]),
    ).toBe("1,204 new · 2 gained records");
    expect(entityChangeLine([])).toBeNull();
  });
});

describe("ledgerNotes", () => {
  const row = {
    state: "succeeded",
    try_number: 1,
    max_tries: 3,
    resource_class: "M",
    started_at: "2026-11-28T10:00:48Z",
    finished_at: "2026-11-28T10:02:36Z",
  };

  it("says how long a step waited and ran, from its own stamps", () => {
    expect(ledgerNotes({ ...row, scheduled_at: "2026-11-28T10:00:00Z" })).toEqual([
      "Waited 48s to start once it was ready.",
      "Ran for 1m 48s.",
    ]);
  });

  it("does not mention a wait too short to matter", () => {
    expect(ledgerNotes({ ...row, scheduled_at: "2026-11-28T10:00:46Z" })).toEqual([
      "Ran for 1m 48s.",
    ]);
  });

  it("says why a retry ran bigger, and what the platform reported", () => {
    expect(
      ledgerNotes({
        ...row,
        try_number: 2,
        resource_class: "L",
        escalated_from: "M",
        termination_reason: "OOMKilled",
      }),
    ).toEqual([
      "Ran for 1m 48s.",
      "Try 2 of 3: the try before ran out of memory at size M, so this one ran at size L.",
      "The platform reported: OOMKilled.",
    ]);
  });

  it("writes spans in seconds, minutes and hours", () => {
    expect(spanWords(9_000)).toBe("9s");
    expect(spanWords(3_725_000)).toBe("1h 02m");
  });
});

/** A ledger row for the replay: `[start, end]` in seconds from a fixed origin. */
function timed(taskId: string, span: [number, number] | null, state = "succeeded"): TaskRow {
  const at = (s: number) => new Date(Date.UTC(2026, 10, 28, 10, 0, s)).toISOString();
  return {
    id: `job-${taskId}`,
    task_id: taskId,
    kind: "pod",
    state,
    try_number: 1,
    live: true,
    archived_reason: null,
    error_class: null,
    error_detail: null,
    resource_class: "M",
    launches: span ? 1 : 0,
    max_tries: 3,
    started_at: span ? at(span[0]) : null,
    finished_at: span ? at(span[1]) : null,
    facts: { deliveries: 2 },
  };
}

describe("replay", () => {
  const tasks = [
    timed("init", [0, 2]),
    timed("ingest", [2, 14]),
    timed("match", [14, 122]),
    timed("finish", null, "upstream_failed"),
  ];

  it("plans the recorded steps in the order they started, the long one longest", () => {
    const plan = replayPlan(tasks);
    expect(plan?.steps.map((step) => step.id)).toEqual(["job-init", "job-ingest", "job-match"]);
    expect(plan?.recordedMs).toBe(122_000);
    const lengths = plan?.steps.map((step) => step.endMs - step.startMs) ?? [];
    expect(lengths[2]).toBeGreaterThan(lengths[1] ?? 0);
    expect(Math.min(...lengths)).toBeGreaterThanOrEqual(260);
  });

  it("has nothing to replay without stamps", () => {
    expect(replayPlan([timed("init", null, "none")])).toBeNull();
  });

  it("shows each step waiting, running, then exactly as recorded", () => {
    const plan = replayPlan(tasks);
    if (!plan) throw new Error("no plan");
    const at = (ms: number) => replayAt(tasks, plan, ms).map((task) => task.state);
    expect(at(0)).toEqual(["running", "none", "none", "none"]);
    const ingest = plan.steps[1];
    expect(at(ingest?.startMs ?? 0)).toEqual(["succeeded", "running", "none", "none"]);
    // A step not yet reached carries no facts, so its result cannot show early.
    expect(replayAt(tasks, plan, 0)[1]?.facts).toEqual({});
    // The end of the replay is the recorded ledger, untouched.
    expect(replayAt(tasks, plan, plan.totalMs)).toEqual(tasks);
  });

  it("names the next moment anything changes", () => {
    const plan = replayPlan(tasks);
    if (!plan) throw new Error("no plan");
    expect(nextBoundary(plan, 0)).toBe(plan.steps[0]?.endMs);
    expect(nextBoundary(plan, plan.totalMs)).toBeNull();
  });
});
