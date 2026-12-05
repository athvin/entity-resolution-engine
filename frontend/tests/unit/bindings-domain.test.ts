import { describe, expect, it } from "vitest";

import {
  PIPELINE_LIVE,
  bindingCaveat,
  describeCadence,
  describeKinds,
  describeLanded,
  describeRead,
  describeTrigger,
  destinationBody,
  keyPatternFor,
  destinationOffers,
  lakeInstant,
  resultKindLabel,
  sourceBody,
  sourceLanes,
  sourceOffers,
  unboundSources,
  type Binding,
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
  it("has S3 pulls on since #1606 merged, and delivery off until #1607 does", () => {
    expect(PIPELINE_LIVE).toEqual({ s3Ingress: true, delivery: false });
  });

  it("says an S3 source is not polled yet, and a destination is not delivering yet", () => {
    const off = { s3Ingress: false, delivery: false };
    expect(bindingCaveat(binding({ provider: "s3" }), off)?.label).toBe("Not polled yet");
    expect(bindingCaveat(destination, off)?.label).toBe("Not delivering yet");
    expect(bindingCaveat(binding({}), off)).toBeNull();
    // This build: S3 sources are polled, so only the destination says "not yet".
    expect(bindingCaveat(binding({ provider: "s3" }), PIPELINE_LIVE)).toBeNull();
    expect(bindingCaveat(destination, PIPELINE_LIVE)?.label).toBe("Not delivering yet");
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
    expect(destinationOffers(connections, PIPELINE_LIVE)).toEqual([
      {
        connection: connections[1],
        offered: false,
        reason: "result delivery is not switched on yet",
      },
    ]);
    expect(destinationOffers(connections, { s3Ingress: false, delivery: true })[0]?.offered).toBe(
      true,
    );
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
