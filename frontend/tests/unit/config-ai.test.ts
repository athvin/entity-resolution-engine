/**
 * The config studio's block picker and block extraction (V7's client half).
 *
 * The model calls themselves are er-server's since #1717 — the prompts, the
 * draft's validation and the starter's checks are pinned in `er-ai`'s
 * `config_assist` tests and er-server's `pg_config_assist`. What stays here is
 * what the browser still does: choose a block, and send exactly that block's
 * text, so the rest of the config never reaches the model.
 */
import { describe, expect, it } from "vitest";

import { EXPLAINABLE_BLOCKS, extractBlock, isExplainableBlock } from "@/lib/config-ai/blocks";

const CURRENT = `tenant: acme
sources:
  - name: crm
    key: crm_id
thresholds:
  review_low: 0.60
  auto_merge: 0.95
`;

describe("the explainable blocks", () => {
  it("accepts exactly the catalogued blocks", () => {
    for (const block of EXPLAINABLE_BLOCKS) {
      expect(isExplainableBlock(block), block).toBe(true);
    }
    for (const block of ["sources", "entity_type", "Blocking", ""]) {
      expect(isExplainableBlock(block), block).toBe(false);
    }
  });
});

describe("extracting one block to explain", () => {
  it("returns just that block, re-serialized", () => {
    const extracted = extractBlock(CURRENT, "thresholds");
    expect(extracted).toContain("thresholds:");
    expect(extracted).toContain("review_low: 0.6");
    // And nothing from the rest of the document — a config whose every key is
    // in context invites an answer about all of them.
    expect(extracted).not.toContain("tenant:");
    expect(extracted).not.toContain("sources");
  });

  it("returns null for a block the config does not have", () => {
    // Shown as "there is no such rule" rather than asking the model about
    // nothing, which would get a confident answer anyway.
    expect(extractBlock(CURRENT, "constraints")).toBeNull();
  });

  it("returns null for a present but empty block", () => {
    expect(extractBlock("tenant: acme\nblocking: []\n", "blocking")).toBeNull();
    expect(extractBlock("tenant: acme\ncomparisons: {}\n", "comparisons")).toBeNull();
  });

  it("returns null rather than throwing on unparseable config", () => {
    expect(extractBlock("tenant: [unclosed", "thresholds")).toBeNull();
  });

  it("survives a block containing a blank line or a column-zero comment", () => {
    // The reason this re-serializes rather than slicing text: the obvious
    // slice (up to the next unindented line) stops at either of these.
    const awkward = [
      "tenant: acme",
      "blocking:",
      "  - name: email",
      "",
      "# a comment at column zero",
      "  - name: phone",
      "sources: []",
    ].join("\n");
    const extracted = extractBlock(awkward, "blocking");
    expect(extracted).toContain("email");
    expect(extracted).toContain("phone");
    expect(extracted).not.toContain("sources");
  });
});
