import { describe, expect, it } from "vitest";

import {
  PIPELINE_LIVE,
  bindingCaveat,
  deliveryAction,
  deliveryInFlight,
  deliverySummary,
  deliveryTriggerLabel,
  describeSize,
  describeCadence,
  describeKinds,
  describeLanded,
  describeRead,
  describeTrigger,
  destinationBody,
  keyPatternFor,
  destinationOffers,
  failureReason,
  journalRuns,
  lakeInstant,
  resultKindLabel,
  sourceBody,
  sourceLanes,
  sourceOffers,
  unboundSources,
  type Binding,
  type DeliveryRow,
  type LastDelivery,
  type SourceFields,
} from "@/lib/domain/bindings";
import type { Connection } from "@/lib/domain/connections";

/**
 * The Pipeline's reading of a dataset's bindings (#1608): what each source
 * reads and how often, what each destination receives and when, and — the
 * part that keeps the screen honest — what it will not offer while the
 * machinery acting on a binding has not shipped.
 */

function binding(overrides: Partial<Binding>): Binding {
  return {
    id: "b1",
    dataset: "default",
    connection_id: "c-sf",
    provider: "salesforce",
    direction: "ingress",
    source: "crm",
    read: { object: "Contact", mode: "incremental" },
    cadence: "15 * * * *",
    schedule_id: "s1",
    result_kinds: null,
    format: null,
    trigger: null,
    path_template: null,
    created_at: "2026-09-22T09:00:00Z",
    ...overrides,
  };
}

function connection(id: string, provider: string, directions: string[], active = true): Connection {
  return {
    id,
    name: id,
    provider,
    directions,
    settings: {},
    active,
    created_at: "2026-09-21T09:00:00Z",
  };
}

const destination = binding({
  id: "b2",
  connection_id: "c-s3",
  provider: "s3",
  direction: "egress",
  source: null,
  read: null,
  cadence: null,
  schedule_id: null,
  result_kinds: ["golden", "lineage"],
  format: "parquet",
  trigger: "after_run",
  path_template: "{dataset}/{run_id}/{kind}.{format}",
});

describe("cadence and trigger in words", () => {
  it("says a cron as a sentence, and keeps the cron when it has none", () => {
    expect(describeCadence("15 * * * *")).toBe("Every hour at :15");
    expect(describeCadence("0 2 * * *")).toBe("Every day at 02:00 UTC");
    expect(describeCadence("0 2 1-7 * 1")).toBe("0 2 1-7 * 1");
    expect(describeCadence("continuous")).toBe("As files arrive, checked every minute");
    expect(describeCadence(null)).toBe("No cadence");
  });

  it("says after_run as after every run", () => {
    expect(describeTrigger("after_run")).toBe("After every run");
    expect(describeTrigger("0 6 * * 1")).toBe("Every Monday at 06:00 UTC");
    expect(describeTrigger(undefined)).toBe("No trigger");
  });

  it("names result kinds in er-server's order of mention", () => {
    expect(describeKinds(["golden", "lineage"])).toBe("Golden records, lineage");
    expect(describeKinds(["entity_events"])).toBe("Entity changes");
    expect(describeKinds([])).toBe("Nothing");
    expect(describeKinds(null)).toBe("Nothing");
    expect(resultKindLabel("something_new")).toBe("something_new");
  });
});

describe("what a source reads", () => {
  it("is the Salesforce object and how much of it each pull fetches", () => {
    expect(describeRead(binding({}))).toBe("Contact, records changed since the last pull");
    expect(
      describeRead(binding({ read: { object: "Lead", mode: "full", where: "Rating = 'Hot'" } })),
    ).toBe("Lead, every record each time, where Rating = 'Hot'");
    expect(describeRead(binding({ read: {} }))).toBeNull();
  });

  it("is the key pattern for S3, with the source filled in", () => {
    expect(
      describeRead(binding({ provider: "s3", read: { key_pattern: "drops/{source}/*.csv" } })),
    ).toBe("drops/crm/*.csv");
    expect(describeRead(binding({ provider: "s3", read: null }))).toBe("crm/*.csv");
    expect(describeRead(binding({ provider: "sftp" }))).toBeNull();
  });
});

describe("the seam for what has not shipped", () => {
  it("has S3 pulls on since #1606 merged, and delivery on since #1607 did", () => {
    expect(PIPELINE_LIVE).toEqual({ s3Ingress: true, delivery: true });
  });

  it("says an S3 source is not polled yet, and a destination is not delivering yet", () => {
    const off = { s3Ingress: false, delivery: false };
    expect(bindingCaveat(binding({ provider: "s3" }), off)?.label).toBe("Not polled yet");
    expect(bindingCaveat(destination, off)?.label).toBe("Not delivering yet");
    expect(bindingCaveat(binding({}), off)).toBeNull();
    // This build: S3 sources are polled and destinations deliver.
    expect(bindingCaveat(binding({ provider: "s3" }), PIPELINE_LIVE)).toBeNull();
    expect(bindingCaveat(destination, PIPELINE_LIVE)).toBeNull();
  });

  it("says nothing once each lands", () => {
    const live = { s3Ingress: true, delivery: true };
    expect(bindingCaveat(binding({ provider: "s3" }), live)).toBeNull();
    expect(bindingCaveat(destination, live)).toBeNull();
  });

  it("offers Salesforce pulls, lists S3 ones with the reason, and leaves out what cannot feed", () => {
    const connections = [
      connection("c-sf", "salesforce", ["ingress", "egress"]),
      connection("c-s3", "s3", ["ingress"]),
      connection("c-out", "s3", ["egress"]),
      connection("c-gone", "salesforce", ["ingress"], false),
      connection("c-ftp", "sftp", ["ingress"]),
    ];
    expect(
      sourceOffers(connections, { s3Ingress: false, delivery: false }).map((o) => [
        o.connection.id,
        o.offered,
        o.reason,
      ]),
    ).toEqual([
      ["c-sf", true, null],
      ["c-s3", false, "pulling from S3 is not switched on yet"],
      ["c-ftp", false, "this screen cannot set it up"],
    ]);
    expect(
      sourceOffers(connections, PIPELINE_LIVE).find((o) => o.connection.id === "c-s3")?.offered,
    ).toBe(true);
  });

  it("offers a file destination only on S3 that carries data out, once delivery exists", () => {
    const connections = [
      connection("c-sf", "salesforce", ["egress"]),
      connection("c-out", "s3", ["egress"]),
      connection("c-in", "s3", ["ingress"]),
    ];
    expect(destinationOffers(connections, { s3Ingress: true, delivery: false })).toEqual([
      {
        connection: connections[1],
        offered: false,
        reason: "result delivery is not switched on yet",
      },
    ]);
    expect(destinationOffers(connections, PIPELINE_LIVE)).toEqual([
      { connection: connections[1], offered: true, reason: null },
    ]);
  });
});

describe("the sources side", () => {
  const sources = [
    { name: "crm", priority_rank: 1 },
    { name: "billing", priority_rank: 2 },
  ];

  it("is one lane per published source, in config order, each with its pull", () => {
    const lanes = sourceLanes(sources, [binding({}), destination]);
    expect(lanes.map((l) => [l.source, l.binding?.id ?? null])).toEqual([
      ["crm", "b1"],
      ["billing", null],
    ]);
    expect(unboundSources(lanes)).toEqual(["billing"]);
  });

  it("keeps a pull whose source the published config no longer declares, so it can be removed", () => {
    const lanes = sourceLanes(sources, [binding({ id: "b9", source: "legacy" })]);
    expect(lanes.map((l) => l.source)).toEqual(["crm", "billing", "legacy"]);
    expect(lanes[2]?.priority_rank).toBeNull();
  });
});

describe("a new source's body", () => {
  const fields: SourceFields = {
    connection: { id: "c-sf", provider: "salesforce" },
    source: "crm",
    cadence: "0 6 * * *",
    object: " Account ",
    mode: "full",
    where: "",
    folder: "",
  };

  it("carries exactly what er-server's BindingIn takes for a Salesforce pull", () => {
    expect(sourceBody(fields)).toEqual({
      ok: true,
      body: {
        connection_id: "c-sf",
        direction: "ingress",
        source: "crm",
        cadence: "0 6 * * *",
        read: { object: "Account", mode: "full" },
      },
    });
    const filtered = sourceBody({ ...fields, where: " IsDeleted = false " });
    expect(filtered.ok && filtered.body.read).toEqual({
      object: "Account",
      mode: "full",
      where: "IsDeleted = false",
    });
  });

  it("builds an S3 key pattern from a folder, in the one shape the poller reads", () => {
    const s3 = { ...fields, connection: { id: "c-s3", provider: "s3" }, cadence: "continuous" };
    expect(sourceBody(s3)).toMatchObject({ ok: true, body: { read: {} } });
    expect(sourceBody({ ...s3, folder: " /in/bound/ " })).toMatchObject({
      ok: true,
      body: { read: { key_pattern: "in/bound/{source}/*.csv" } },
    });
    expect(sourceBody({ ...s3, folder: "in/*" })).toEqual({
      ok: false,
      error: "The folder is a path like inbound or exports/daily.",
    });
  });

  it("refuses a folder the poller's pattern cannot hold", () => {
    expect(keyPatternFor("")).toBeUndefined();
    expect(keyPatternFor("inbound")).toBe("inbound/{source}/*.csv");
    for (const bad of ["{source}", "a/../b", "a//b", "x*"]) {
      expect(keyPatternFor(bad)).toBeNull();
    }
  });

  it("names the first thing missing", () => {
    expect(sourceBody({ ...fields, connection: null })).toMatchObject({ ok: false });
    expect(sourceBody({ ...fields, source: "" })).toMatchObject({ ok: false });
    expect(sourceBody({ ...fields, cadence: " " })).toMatchObject({ ok: false });
    expect(sourceBody({ ...fields, object: "" })).toEqual({
      ok: false,
      error: "Name the Salesforce object to pull, like Account.",
    });
  });
});

describe("a new destination's body", () => {
  const fields = {
    connection: { id: "c-s3" },
    result_kinds: ["lineage", "golden"],
    format: "csv",
    trigger: "after_run",
    path_template: "",
  };

  it("orders the kinds as er-server does and leaves the default key to the server", () => {
    expect(destinationBody(fields)).toEqual({
      ok: true,
      body: {
        connection_id: "c-s3",
        direction: "egress",
        result_kinds: ["golden", "lineage"],
        format: "csv",
        trigger: "after_run",
      },
    });
    const keyed = destinationBody({ ...fields, path_template: "out/{run_id}/{kind}.csv" });
    expect(keyed.ok && keyed.body.path_template).toBe("out/{run_id}/{kind}.csv");
  });

  it("names the first thing missing", () => {
    expect(destinationBody({ ...fields, connection: null })).toMatchObject({ ok: false });
    expect(destinationBody({ ...fields, result_kinds: ["nonsense"] })).toMatchObject({ ok: false });
    expect(destinationBody({ ...fields, format: "xlsx" })).toMatchObject({ ok: false });
    expect(destinationBody({ ...fields, trigger: "" })).toMatchObject({ ok: false });
  });

  it("refuses duplicate groups as CSV before er-server has to", () => {
    expect(destinationBody({ ...fields, result_kinds: ["duplicates"] })).toEqual({
      ok: false,
      error:
        "Duplicate groups are delivered as JSONL or Parquet — a group's member list does not flatten into CSV.",
    });
    expect(
      destinationBody({ ...fields, result_kinds: ["duplicates"], format: "parquet" }),
    ).toMatchObject({ ok: true });
  });
});

describe("a destination's last delivery", () => {
  const last = (overrides: Partial<LastDelivery>): LastDelivery => ({
    run_id: "run-2",
    state: "sent",
    sent: ["golden", "lineage"],
    failed: [],
    at: "2026-12-05T22:41:03Z",
    ...overrides,
  });

  it("is nothing yet for a destination that has delivered nothing", () => {
    expect(deliverySummary(null)).toBeNull();
    expect(deliverySummary(undefined)).toBeNull();
  });

  it("says what was sent", () => {
    expect(deliverySummary(last({}))).toEqual({
      tone: "positive",
      label: "Sent",
      summary: "Golden records, lineage",
      reason: null,
    });
  });

  it("lists kinds in a destination's order, though er-server summarises them alphabetically", () => {
    expect(deliverySummary(last({ sent: ["lineage", "golden"] }))?.summary).toBe(
      "Golden records, lineage",
    );
  });

  it("says an access refusal plainly, as a failure with its reason and what to do", () => {
    const refused = deliverySummary(
      last({
        state: "failed",
        sent: [],
        // Alphabetical, as `latest_by_binding` orders them.
        failed: [
          { kind: "duplicates", error_class: "access" },
          { kind: "golden", error_class: "access" },
        ],
      }),
    );
    expect(refused).toMatchObject({
      tone: "negative",
      label: "Failed",
      summary: "Golden records, duplicate groups not delivered",
      reason: { label: "Access refused" },
    });
    expect(refused?.reason?.detail).toContain("The connection's role refused this system");
  });

  it("names what went and what did not when a delivery was partial", () => {
    expect(
      deliverySummary(
        last({
          state: "failed",
          sent: ["golden"],
          failed: [{ kind: "lineage", error_class: "transient" }],
        }),
      ),
    ).toMatchObject({
      summary: "Golden records sent; lineage not",
      reason: { label: "Network or service error" },
    });
    expect(
      deliverySummary(
        last({
          state: "failed",
          sent: [],
          failed: [
            { kind: "golden", error_class: "access" },
            { kind: "lineage", error_class: "conflict" },
          ],
        }),
      )?.reason?.label,
    ).toBe("Several reasons");
  });

  it("is under way while its job runs", () => {
    expect(deliverySummary(last({ state: "queued", sent: [] }))).toMatchObject({
      tone: "brand",
      label: "Delivering",
      summary: "Under way",
    });
    expect(deliverySummary(last({ state: "queued", sent: ["golden"] }))?.summary).toBe(
      "Golden records sent so far",
    );
  });

  it("puts each failure class in words, and keeps one it has not met as it is", () => {
    for (const known of ["access", "transient", "conflict", "precondition", "internal"]) {
      const reason = failureReason(known);
      expect(reason.label).not.toBe(known);
      expect(reason.detail).toBeTruthy();
    }
    expect(failureReason("quota")).toEqual({ label: "quota", detail: null });
    expect(failureReason(null)).toEqual({ label: "Not delivered", detail: null });
  });

  it("offers a retry of the failed run, delivery of the latest otherwise, and nothing while one runs", () => {
    expect(deliveryAction(null)).toEqual({ label: "Deliver now", body: {} });
    expect(deliveryAction(last({}))).toEqual({ label: "Deliver now", body: {} });
    expect(deliveryAction(last({ state: "failed" }))).toEqual({
      label: "Retry",
      body: { run_id: "run-2" },
    });
    expect(deliveryAction(last({ state: "queued" }))).toBeNull();
  });

  it("reads the bindings again sooner only while a delivery is on its way", () => {
    expect(deliveryInFlight(undefined)).toBe(false);
    expect(deliveryInFlight([binding({}), { ...destination, last_delivery: last({}) }])).toBe(
      false,
    );
    expect(deliveryInFlight([{ ...destination, last_delivery: last({ state: "queued" }) }])).toBe(
      true,
    );
  });
});

describe("a destination's journal", () => {
  const row = (overrides: Partial<DeliveryRow>): DeliveryRow => ({
    id: "d1",
    binding_id: "b2",
    connection_id: "c-s3",
    run_id: "run-2",
    kind: "golden",
    format: "parquet",
    snapshot: 41,
    trigger: "after_run",
    state: "sent",
    attempts: 1,
    created_at: "2026-12-05T22:41:00Z",
    updated_at: "2026-12-05T22:41:03Z",
    ...overrides,
  });

  it("is one entry per run, newest first, its kinds in a destination's order", () => {
    const runs = journalRuns([
      row({ id: "d4", run_id: "run-2", kind: "lineage", updated_at: "2026-12-05T22:41:09Z" }),
      row({ id: "d3", run_id: "run-2", kind: "golden" }),
      row({ id: "d2", run_id: "run-1", kind: "golden", trigger: "manual" }),
    ]);
    expect(runs.map((r) => [r.run_id, r.trigger, r.at, r.rows.map((x) => x.kind)])).toEqual([
      ["run-2", "after_run", "2026-12-05T22:41:09Z", ["golden", "lineage"]],
      ["run-1", "manual", "2026-12-05T22:41:03Z", ["golden"]],
    ]);
    expect(journalRuns([])).toEqual([]);
  });

  it("says what queued a delivery, and a file's size", () => {
    expect(deliveryTriggerLabel("after_run")).toBe("after the run");
    expect(deliveryTriggerLabel("schedule")).toBe("on schedule");
    expect(deliveryTriggerLabel("manual")).toBe("by hand");
    expect(deliveryTriggerLabel("webhook")).toBe("webhook");
    expect(describeSize(1)).toBe("1 byte");
    expect(describeSize(812)).toBe("812 bytes");
    expect(describeSize(88_412)).toBe("86.3 KB");
    expect(describeSize(19 * 1024 * 1024)).toBe("19.0 MB");
    expect(describeSize(3 * 1024 ** 5)).toBe("3072.0 TB");
  });
});

describe("the last landed delivery", () => {
  it("says what changed and leaves the zeros out", () => {
    expect(
      describeLanded({ new_count: 1200, changed_count: 3, unchanged_count: 9, tombstone_count: 0 }),
    ).toBe("1,200 new, 3 changed");
    expect(
      describeLanded({ new_count: 0, changed_count: 0, unchanged_count: 0, tombstone_count: 2 }),
    ).toBe("2 removed");
  });

  it("says an identical delivery is identical, not a failure", () => {
    expect(
      describeLanded({ new_count: 0, changed_count: 0, unchanged_count: 300, tombstone_count: 0 }),
    ).toBe("300 unchanged — nothing new");
    expect(
      describeLanded({ new_count: 0, changed_count: 0, unchanged_count: 0, tombstone_count: 0 }),
    ).toBe("empty — nothing in it");
  });

  it("reads naive lake text as UTC, and leaves anything else alone", () => {
    expect(lakeInstant("2026-09-24 06:00:10")).toBe("2026-09-24T06:00:10Z");
    expect(lakeInstant("2026-09-24 06:00:10.123456")).toBe("2026-09-24T06:00:10.123456Z");
    expect(lakeInstant("2026-09-24T06:00:10Z")).toBe("2026-09-24T06:00:10Z");
  });
});
