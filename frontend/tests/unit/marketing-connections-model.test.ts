import { readFileSync } from "node:fs";
import path from "node:path";

import { describe, expect, it } from "vitest";

import {
  ALL_BINDINGS,
  CONNECTIONS,
  DATASETS,
  POSTER,
  bindingId,
  datasetsUsing,
  has,
  setups,
  supports,
  toggle,
} from "@/components/marketing/scene/connections-model";

/*
 * The /integrations connections board (#1631) offers only connections a
 * customer can use today, and says truthfully which are set up once for the
 * organisation and which per dataset.
 */

describe("the connections board", () => {
  it("offers only connections the feature inventory marks VERIFIED", () => {
    // The inventory row each side of each connection stands on. S3 (before
    // #1606/#1607) or SFTP added to CONNECTIONS without a row here fails.
    const ROWS: Record<string, string> = {
      "salesforce:in": "Scheduled pulls",
      "salesforce:out": "Merge duplicates inside Salesforce",
      "api:in": "Push records by API",
      "api:out": "Golden records",
      "csv:in": "CSV upload",
      "csv:out": "Export",
      "webhook:out": "Webhooks",
    };
    // Writeback is claimed for Salesforce only, by the owner's decision of
    // 2026-12-02 recorded in the inventory, not by a VERIFIED row.
    const OWNER_CONFIRMED = new Set(["salesforce:out"]);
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
    for (const spec of CONNECTIONS) {
      for (const side of ["in", "out"] as const) {
        if (spec.sides[side] === undefined) continue;
        const key = `${spec.key}:${side}`;
        const row = ROWS[key];
        expect(row, `${key} names its inventory row`).toBeDefined();
        if (OWNER_CONFIRMED.has(key)) continue;
        expect(status(row ?? ""), `${key}: "${row ?? ""}"`).toBe("VERIFIED");
      }
    }
  });

  it("calls only Salesforce an organisation-wide connection, which is true today", () => {
    expect(CONNECTIONS.filter((spec) => spec.scope === "org").map((spec) => spec.key)).toEqual([
      "salesforce",
    ]);
  });

  it("lets a webhook only take records out", () => {
    expect(supports("webhook", "out")).toBe(true);
    expect(supports("webhook", "in")).toBe(false);
    const refused = toggle(POSTER, { connection: "webhook", dataset: "accounts", side: "in" });
    expect(refused).toBe(POSTER);
  });

  it("opens with one Salesforce connection feeding both datasets", () => {
    expect(datasetsUsing(POSTER, "salesforce")).toBe(DATASETS.length);
    // Salesforce counts once however many datasets use it; each per-dataset
    // connection counts once per dataset.
    expect(setups(POSTER)).toBe(1 + 1 + 1 + 1);
  });

  it("counts a per-dataset connection once per dataset that uses it", () => {
    const both = toggle(POSTER, { connection: "csv", dataset: "customers", side: "in" });
    expect(setups(both)).toBe(setups(POSTER) + 1);
    const third = toggle(POSTER, { connection: "salesforce", dataset: "customers", side: "out" });
    expect(setups(third)).toBe(setups(POSTER));
  });

  it("adds and removes a binding without reordering the rest", () => {
    const binding = { connection: "api", dataset: "accounts", side: "out" } as const;
    const added = toggle(POSTER, binding);
    expect(has(added, binding)).toBe(true);
    const order = ALL_BINDINGS.map(bindingId).filter((id) => added.map(bindingId).includes(id));
    expect(added.map(bindingId)).toEqual(order);
    expect(toggle(added, binding).map(bindingId)).toEqual(POSTER.map(bindingId));
  });

  it("links every card to a section the docs actually have", () => {
    const docs = readFileSync(
      path.resolve(__dirname, "../../src/app/(marketing)/docs/page.tsx"),
      "utf8",
    );
    const reference = readFileSync(
      path.resolve(__dirname, "../../src/lib/docs/openapi-reference.ts"),
      "utf8",
    );
    for (const spec of CONNECTIONS) {
      const [page, anchor] = spec.docs.split("#");
      expect(anchor, spec.docs).toBeTruthy();
      const source = page === "/docs/api" ? reference : docs;
      expect(source, spec.docs).toMatch(new RegExp(`id(=|: )"${anchor ?? ""}"`));
    }
  });
});
