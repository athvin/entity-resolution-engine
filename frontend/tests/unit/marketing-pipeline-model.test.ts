import { readFileSync } from "node:fs";
import path from "node:path";

import { describe, expect, it } from "vitest";

import publicDoc from "@/lib/api/openapi.public.json";
import {
  DESTINATIONS,
  POSTER,
  SOURCES,
  calls,
  clock,
  dayAt,
  deliveries,
  printedPath,
  runTimes,
  withDestination,
  withSource,
  withoutDestination,
  withoutSource,
  type JsonValue,
  type Pipeline,
} from "@/components/marketing/scene/pipeline-model";

/*
 * The /product pipeline builder (#1626) shows real operations with
 * illustrative values, and offers only pieces a customer can set up today.
 * These tests hold it to both: `openapi.public.json` for every call, and
 * docs/feature-inventory.md for every source and destination.
 */

type Schema = {
  $ref?: string;
  anyOf?: Schema[];
  oneOf?: Schema[];
  allOf?: Schema[];
  properties?: Record<string, Schema>;
  items?: Schema;
};
type Body = { content?: Record<string, { schema?: Schema }> };
type Parameter = { name: string; in: string };
type Operation = { requestBody?: Body; parameters?: Parameter[] };

const doc = publicDoc as unknown as {
  paths: Record<string, Record<string, Operation | undefined> | undefined>;
  components: { schemas: Record<string, Schema | undefined> };
};

const operation = (method: string, route: string) => doc.paths[route]?.[method.toLowerCase()];

function branches(schema: Schema | undefined): Schema[] {
  if (!schema) return [];
  if (schema.$ref) return branches(doc.components.schemas[schema.$ref.split("/").at(-1) ?? ""]);
  const union = [...(schema.anyOf ?? []), ...(schema.oneOf ?? []), ...(schema.allOf ?? [])];
  return union.length ? union.flatMap(branches) : [schema];
}

/** Shown fields no branch of the schema declares, as dotted paths. */
function missingFields(value: JsonValue, schema: Schema, at = ""): string[] {
  if (typeof value !== "object") return [];
  const options = branches(schema);
  if (Array.isArray(value)) {
    const items = options.flatMap((option) => (option.items ? [option.items] : []));
    return (value as readonly JsonValue[]).flatMap((item, index) =>
      missingFields(item, { anyOf: items }, `${at}${String(index)}.`),
    );
  }
  if (options.length > 0 && options.every((option) => !option.properties)) return [];
  return Object.entries(value as { readonly [field: string]: JsonValue }).flatMap(
    ([field, item]) => {
      const found = options.flatMap((option) => {
        const declared = option.properties?.[field];
        return declared ? [declared] : [];
      });
      return found.length === 0
        ? [`${at}${field}`]
        : missingFields(item, { anyOf: found }, `${at}${field}.`);
    },
  );
}

/** Every piece added, so every call the builder can print is checked. */
const EVERYTHING: Pipeline = DESTINATIONS.reduce(
  (pipeline, spec) => withDestination(pipeline, spec.key),
  SOURCES.reduce((pipeline, spec) => withSource(pipeline, spec.key), POSTER),
);

const CADENCE_VARIANTS: Pipeline[] = [
  EVERYTHING,
  withSource(EVERYTHING, "salesforce", "daily"),
  { ...EVERYTHING, run: "hourly" },
  { ...EVERYTHING, run: "daily" },
];

describe("the pipeline builder's calls", () => {
  it("are operations the public contract has", () => {
    for (const pipeline of CADENCE_VARIANTS) {
      for (const call of calls(pipeline)) {
        expect(
          operation(call.method, call.operation),
          `${call.method} ${call.operation}`,
        ).toBeDefined();
      }
    }
  });

  it("send only fields the contract declares", () => {
    for (const pipeline of CADENCE_VARIANTS) {
      for (const call of calls(pipeline)) {
        const label = `${call.method} ${call.operation}`;
        const op = operation(call.method, call.operation);
        if (call.body) {
          const schema = op?.requestBody?.content?.["application/json"]?.schema;
          expect(schema, `${label} takes a JSON body`).toBeDefined();
          if (schema) expect(missingFields(call.body, schema), label).toEqual([]);
        }
        if (call.query) {
          const declared = (op?.parameters ?? [])
            .filter((p) => p.in === "query")
            .map((p) => p.name);
          for (const name of new URLSearchParams(call.query).keys()) {
            expect(declared, `${label} ?${name}`).toContain(name);
          }
        }
        if (call.line?.startsWith("file=")) {
          expect(op?.requestBody?.content?.["multipart/form-data"], label).toBeDefined();
        }
      }
    }
  });

  it("schedule a Salesforce pull with the params the server's extract parser requires", () => {
    const pull = calls(POSTER).find((call) => call.id === "source-salesforce");
    expect(pull?.body).toMatchObject({
      kind: "extract",
      cron: "15 * * * *",
      params: { object: "Account", source: "salesforce" },
    });
    const params = pull?.body?.params as Record<string, unknown> | undefined;
    expect(typeof params?.connection_id).toBe("string");
    expect(
      calls(withSource(POSTER, "salesforce", "daily")).find((c) => c.piece === "salesforce")?.body,
    ).toMatchObject({ cron: "0 1 * * *" });
  });

  it("connect Salesforce once, and only when the pipeline uses it", () => {
    const connections = (pipeline: Pipeline) =>
      calls(pipeline).filter((call) => call.piece === "connection").length;
    expect(connections(POSTER)).toBe(1);
    const noSalesforce = withoutDestination(withoutSource(POSTER, "salesforce"), "writeback");
    expect(connections(noSalesforce)).toBe(0);
    expect(connections(withoutSource(POSTER, "salesforce"))).toBe(1);
  });

  it("scope the webhook to the dataset and print paths a reader can paste", () => {
    const webhook = calls(POSTER).find((call) => call.piece === "webhook");
    expect(webhook?.body).toMatchObject({ dataset: "accounts", events: ["job.succeeded"] });
    for (const call of calls(EVERYTHING)) {
      expect(printedPath(call)).not.toMatch(/\{(ds|org)\}/);
    }
  });

  it("show no credential that could be real", () => {
    const text = JSON.stringify(calls(EVERYTHING));
    expect(text).not.toMatch(/erk_[A-Za-z0-9]{8,}/);
    const connection = calls(EVERYTHING).find((call) => call.piece === "connection");
    expect(connection?.body?.client_secret).toBe("…");
  });
});

describe("the pipeline itself", () => {
  it("opens on three sources and three destinations, the poster the ticket asks for", () => {
    expect(Object.keys(POSTER.sources)).toHaveLength(3);
    expect(POSTER.destinations).toHaveLength(3);
  });

  it("adds and removes pieces without reshuffling the rest", () => {
    const without = withoutDestination(POSTER, "reads");
    expect(without.destinations).toEqual(["writeback", "webhook"]);
    expect(withDestination(without, "reads").destinations).toEqual([
      "writeback",
      "reads",
      "webhook",
    ]);
    expect(withDestination(POSTER, "writeback")).toBe(POSTER);
    expect(Object.keys(withoutSource(POSTER, "api").sources)).toEqual(["salesforce", "csv"]);
  });

  it("refuses a cadence a source does not have", () => {
    expect(withSource(POSTER, "csv", "hourly").sources.csv).toBe("upload");
  });

  it("offers only pieces the feature inventory marks VERIFIED", () => {
    // The inventory row each piece stands on. A piece added here without a
    // VERIFIED row (S3 before #1606, a chosen trigger before #1607) fails.
    const ROWS: Record<string, string> = {
      salesforce: "Scheduled pulls",
      api: "Push records by API",
      csv: "CSV upload",
      writeback: "Merge duplicates inside Salesforce",
      reads: "Read golden records by API",
      webhook: "Webhooks",
      export: "Bulk export by API",
    };
    // Writeback is claimed for Salesforce only, by the owner's decision of
    // 2026-12-02 recorded in the inventory, not by a VERIFIED row.
    const OWNER_CONFIRMED = new Set(["writeback"]);
    const inventory = readFileSync(
      path.resolve(__dirname, "../../../docs/feature-inventory.md"),
      "utf8",
    );
    const status = (feature: string) =>
      inventory
        .split("\n")
        .find((line) => line.split("|")[1]?.trim() === feature)
        ?.split("|")[3]
        ?.trim();
    for (const key of [...SOURCES.map((s) => s.key), ...DESTINATIONS.map((d) => d.key)]) {
      const row = ROWS[key];
      expect(row, `${key} names its inventory row`).toBeDefined();
      if (OWNER_CONFIRMED.has(key)) continue;
      expect(status(row ?? ""), `${key}: "${row ?? ""}"`).toBe("VERIFIED");
    }
  });
});

describe("one example day", () => {
  it("lands each source's deliveries on its own cadence", () => {
    expect(deliveries("salesforce", "hourly")).toHaveLength(24);
    expect(deliveries("salesforce", "daily")).toEqual([{ at: 1, records: 286 }]);
    expect(deliveries("csv", "upload")).toHaveLength(1);
  });

  it("resolves what arrived at each run and holds the rest", () => {
    const start = dayAt(POSTER, 0);
    expect(start).toEqual({ waiting: 0, resolved: 0, runs: 0, lastRun: null });
    const morning = dayAt(POSTER, 5.5);
    expect(morning.runs).toBe(0);
    expect(morning.waiting).toBeGreaterThan(0);
    const afterRun = dayAt(POSTER, 6);
    expect(afterRun.runs).toBe(1);
    expect(afterRun.waiting).toBe(0);
    expect(afterRun.resolved).toBe(morning.waiting);
    const end = dayAt(POSTER, 24);
    expect(end.runs).toBe(runTimes("every6").length);
    expect(end.waiting).toBe(0);
  });

  it("leaves records waiting all day under a once-a-day run", () => {
    const daily = { ...POSTER, run: "daily" as const };
    expect(dayAt(daily, 24).waiting).toBeGreaterThan(dayAt(daily, 24).resolved);
  });

  it("tells the time", () => {
    expect(clock(0)).toBe("00:00");
    expect(clock(10.5)).toBe("10:30");
    expect(clock(23.25)).toBe("23:15");
    expect(clock(24)).toBe("24:00");
  });
});
