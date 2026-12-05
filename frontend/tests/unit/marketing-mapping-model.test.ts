import { describe, expect, it } from "vitest";

import { DEMO_DATASETS } from "@/components/marketing/demo/story-model";
import { MERIDIAN_ENTITY, MERIDIAN_SOURCES } from "@/components/marketing/scene/meridian";
import {
  ACCOUNTS_FOLDED,
  AI_ANSWER,
  ATTRIBUTES,
  COLUMNS,
  DATASET,
  DECOY,
  DESK_PLAYED,
  DESK_START,
  FILE_TEXT,
  LEFT_FOR_YOU,
  RECORD_ID,
  ROWS,
  aiQueue,
  attributeOf,
  canAsk,
  fillRate,
  foldSlot,
  keptColumns,
  missing,
  playScript,
  ready,
  recordIdFinding,
  recordIdLine,
  reduceDesk,
  scriptedStatuses,
  shapesOf,
  statusOf,
  type DeskAction,
  type DeskState,
} from "@/components/marketing/scene/mapping-model";
import { ACCOUNT_CANONICAL_ATTRIBUTES, parseCsv, suggestMapping } from "@/lib/domain/csv-profile";

const run = (actions: readonly DeskAction[], from: DeskState = DESK_START) =>
  actions.reduce(reduceDesk, from);

/** Every answer AI gives, as the desk would receive it after one ask. */
const answered = run([
  { type: "ask" },
  ...aiQueue(reduceDesk(DESK_START, { type: "ask" })).map(
    (suggestion) => ({ type: "suggest", suggestion }) as const,
  ),
  { type: "answered" },
]);

describe("the mapping desk's dataset and file", () => {
  it("opens on Home 03's Accounts dataset and its promise", () => {
    expect(DATASET).toEqual({
      name: "Accounts",
      promise: DEMO_DATASETS[0].grainLine,
      holds: "Companies",
    });
    expect(DATASET.promise).toBe("One golden record per account");
  });

  it("maps onto the account type's own attributes, in the product's words", () => {
    expect(ATTRIBUTES.map((attribute) => attribute.key)).toEqual([...ACCOUNT_CANONICAL_ATTRIBUTES]);
    expect(ATTRIBUTES.map((attribute) => attribute.label)).toEqual([
      "Company",
      "Domain",
      "Phone",
      "Street",
      "City",
      "Region",
      "Postal",
    ]);
  });

  // The file AI help exists for: the wizard's header hints recognise none of
  // its columns, so nothing is pre-filled and the desk starts empty honestly.
  it("is a file the wizard's header hints cannot map", () => {
    expect(suggestMapping([...COLUMNS], "account")).toEqual({});
  });

  it("round-trips through the product's CSV parser", () => {
    const [header, ...rows] = parseCsv(FILE_TEXT);
    expect(header).toEqual([...COLUMNS]);
    expect(rows).toEqual(ROWS.map((row) => COLUMNS.map((column) => row.cells[column])));
  });

  it("carries Meridian Supply's raw values from the shared scene model", () => {
    const names = ROWS.filter((row) => row.entity === MERIDIAN_ENTITY).map(
      (row) => row.cells["Acct Name"],
    );
    expect(names).toContain(MERIDIAN_SOURCES[0].raw.name);
    expect(names).toContain(MERIDIAN_SOURCES[1].raw.name);
  });

  it("folds eight rows into four accounts, counted from the rows", () => {
    expect(ROWS).toHaveLength(8);
    expect(ACCOUNTS_FOLDED).toHaveLength(new Set(ROWS.map((row) => row.entity)).size);
    expect(ACCOUNTS_FOLDED.map((account) => account.entity)).toEqual([
      MERIDIAN_ENTITY,
      "E-1187",
      "E-1312",
      "E-1190",
    ]);
    expect(ACCOUNTS_FOLDED[0]?.rows).toEqual([0, 2, 5]);
    expect(foldSlot(5)).toEqual({ group: 0, member: 2 });
    expect(foldSlot(4)).toEqual({ group: 3, member: 0 });
  });
});

describe("mapping by hand", () => {
  it("puts a column on an attribute, and moves it when it is dropped elsewhere", () => {
    const placed = run([{ type: "place", column: "Web", target: "phone" }]);
    expect(placed.mapping).toEqual({ phone: "Web" });
    const moved = reduceDesk(placed, { type: "place", column: "Web", target: "domain" });
    expect(moved.mapping).toEqual({ domain: "Web" });
    expect(statusOf(moved)).toContain("Web moved from Phone to Domain");
  });

  it("works by picking up and putting down, the keyboard and touch path", () => {
    const picked = reduceDesk(DESK_START, { type: "pick", column: "Ph#" });
    expect(picked.picked).toBe("Ph#");
    expect(statusOf(picked)).toContain("Escape");
    const dropped = reduceDesk(picked, { type: "pick", column: null });
    expect(dropped.picked).toBeNull();
    const placed = reduceDesk(picked, { type: "place", column: "Ph#", target: "phone" });
    expect(placed.picked).toBeNull();
    expect(attributeOf(placed, "Ph#")).toBe("phone");
  });

  it("catches a second column sent to a taken attribute, and replaces nothing until asked", () => {
    const first = run([{ type: "place", column: "Acct Name", target: "company_name" }]);
    const caught = reduceDesk(first, {
      type: "place",
      column: DECOY.column,
      target: "company_name",
    });
    expect(caught.mapping.company_name).toBe("Acct Name");
    expect(caught.conflict).toEqual({ attribute: "company_name", column: "DBA" });
    expect(statusOf(caught)).toBe(
      "Caught: Company already takes Acct Name, and an attribute takes one column. Keep Acct Name, or use DBA instead?",
    );
    expect(ready(caught)).toBe(false);

    const kept = reduceDesk(caught, { type: "resolve", use: "kept" });
    expect(kept.mapping.company_name).toBe("Acct Name");
    expect(kept.conflict).toBeNull();
    expect(statusOf(kept)).toContain("DBA stays with the record, unmapped");

    const replaced = reduceDesk(caught, { type: "resolve", use: "dropped" });
    expect(replaced.mapping.company_name).toBe("DBA");
    expect(statusOf(replaced)).toContain("Company now takes DBA instead of Acct Name");
  });

  it("unmaps, and keeps an unmapped column rather than dropping it", () => {
    const placed = run([{ type: "place", column: "Owner", target: "addr_city" }]);
    expect(keptColumns(placed)).not.toContain("Owner");
    const unmapped = reduceDesk(placed, { type: "unmap", attribute: "addr_city" });
    expect(unmapped.mapping).toEqual({});
    expect(keptColumns(unmapped)).toContain("Owner");
  });
});

describe("AI suggests, the person decides", () => {
  it("answers in the product's shape: an attribute, a column and a reason, and no score", () => {
    for (const suggestion of AI_ANSWER) {
      expect(Object.keys(suggestion).sort()).toEqual(["attribute", "column", "reason"]);
      expect(suggestion.reason.length).toBeGreaterThan(0);
      expect(suggestion.reason.length).toBeLessThanOrEqual(200);
      expect(suggestion.reason).not.toMatch(/\d+\s*%|confiden/i);
    }
    // An attribute takes one column, and a column feeds one attribute.
    expect(new Set(AI_ANSWER.map((s) => s.attribute)).size).toBe(AI_ANSWER.length);
    expect(new Set(AI_ANSWER.map((s) => s.column)).size).toBe(AI_ANSWER.length);
  });

  it("quotes the shapes the product sends, never a value", () => {
    expect(shapesOf("Web")).toEqual(["a.a", "a.a.a"]);
    const values = new Set(ROWS.flatMap((row) => Object.values(row.cells)));
    for (const suggestion of AI_ANSWER)
      for (const value of values)
        if (value.length > 3) expect(suggestion.reason).not.toContain(value);
    expect(fillRate("Acct Name")).toBe(1);
    expect(AI_ANSWER.find((s) => s.column === "Acct Name")?.reason).toContain("every row");
  });

  it("leaves what it is unsure of, and says so", () => {
    expect(AI_ANSWER.some((s) => s.attribute === LEFT_FOR_YOU.attribute)).toBe(false);
    expect(answered.mapping[LEFT_FOR_YOU.attribute]).toBeUndefined();
    expect(statusOf(answered)).toBe(
      "AI filled 6: check each before you go on. It left Region for you. Still to do: map Region; choose the record id.",
    );
  });

  it("never overwrites a choice the person made, even one made while it was answering", () => {
    const mine = run([{ type: "place", column: "DBA", target: "company_name" }]);
    expect(aiQueue(mine).some((s) => s.attribute === "company_name")).toBe(false);

    const asked = reduceDesk(DESK_START, { type: "ask" });
    const queue = aiQueue(asked);
    const interrupted = reduceDesk(asked, { type: "place", column: "DBA", target: "company_name" });
    const after = run(
      queue.map((suggestion) => ({ type: "suggest", suggestion }) as const),
      interrupted,
    );
    expect(after.mapping.company_name).toBe("DBA");
    expect(after.reasons.company_name).toBeUndefined();
    // Nor does it propose a column the person already used.
    const used = run([{ type: "place", column: "Acct Name", target: "addr_city" }]);
    expect(aiQueue(used).some((s) => s.column === "Acct Name")).toBe(false);
  });

  it("is only offered while something is unmapped", () => {
    expect(canAsk(DESK_START)).toBe(true);
    expect(canAsk(DESK_PLAYED)).toBe(false);
    expect(reduceDesk(DESK_PLAYED, { type: "ask" })).toBe(DESK_PLAYED);
  });

  it("drops a reason once the person changes what AI filled", () => {
    expect(answered.reasons.domain).toBeDefined();
    const changed = reduceDesk(answered, { type: "unmap", attribute: "domain" });
    expect(changed.reasons.domain).toBeUndefined();
  });
});

describe("the record id", () => {
  it("is judged by the wizard's own integrity check", () => {
    expect(recordIdFinding("Acct ID")).toBeNull();
    expect(recordIdFinding("Acct Name")).toMatchObject({ severity: "block", rows: 1 });
    expect(recordIdFinding("Web")).toMatchObject({ severity: "block", rows: 2 });
    expect(recordIdFinding("DBA")?.message).toContain("empty");
    expect(recordIdLine("Acct ID")).toBe("8 rows, 8 ids: each row named once.");
    expect(recordIdLine("Acct Name")).toBe(
      "Repeats on 1 row: a later row would overwrite an earlier one.",
    );
    expect(recordIdLine("DBA")).toBe("Empty on 6 rows: a row without an id cannot be addressed.");
  });

  it("does not move a column off an attribute, and says whose job the accounts are", () => {
    const both = run([
      { type: "place", column: "Acct Name", target: "company_name" },
      { type: "place", column: "Acct Name", target: RECORD_ID },
    ]);
    expect(both.mapping.company_name).toBe("Acct Name");
    expect(both.recordId).toBe("Acct Name");
    expect(statusOf(both)).toContain("Rows that are the same account are matching's job");
    expect(missing(both)).toContain("choose a record id that does not repeat");
  });
});

describe("finding the accounts", () => {
  it("waits for every attribute, a clean record id and no open conflict", () => {
    expect(reduceDesk(answered, { type: "fold" }).folded).toBe(false);
    const nearly = run(
      [
        { type: "place", column: "St", target: "addr_region" },
        { type: "place", column: "Web", target: RECORD_ID },
      ],
      answered,
    );
    expect(reduceDesk(nearly, { type: "fold" }).folded).toBe(false);
    const done = reduceDesk(nearly, { type: "place", column: "Acct ID", target: RECORD_ID });
    expect(ready(done)).toBe(true);
    const folded = reduceDesk(done, { type: "fold" });
    expect(folded.folded).toBe(true);
    expect(statusOf(folded)).toBe(
      "8 rows, 4 accounts. Meridian Supply's 3 rows are one account, E-1042.",
    );
    // A change afterwards unfolds them: the run is for the mapping on screen.
    expect(reduceDesk(folded, { type: "unmap", attribute: "domain" }).folded).toBe(false);
  });

  it("plays the usual path to the end: every catch on the way, then the accounts", () => {
    expect(DESK_PLAYED.folded).toBe(true);
    expect(DESK_PLAYED.recordId).toBe("Acct ID");
    expect(DESK_PLAYED.mapping.company_name).toBe("Acct Name");
    expect(DESK_PLAYED.mapping.addr_region).toBe("St");
    expect(keptColumns(DESK_PLAYED)).toEqual(["DBA", "Owner"]);
    const statuses = scriptedStatuses();
    expect(statuses.some((s) => s.startsWith("Caught: Company already takes Acct Name"))).toBe(
      true,
    );
    expect(statuses.some((s) => s.startsWith("Caught: Acct Name cannot be the record id"))).toBe(
      true,
    );
    expect(playScript().at(-1)).toEqual({ type: "fold" });
  });

  // The honesty rules the inventory sets: AI suggests and a person confirms;
  // it never decides, maps by itself or merges anything, and the desk shows no
  // grain check (#1612) and no source analysis (#1614).
  it("never claims more than the product does", () => {
    const words = [statusOf(DESK_START), ...scriptedStatuses(), ...AI_ANSWER.map((s) => s.reason)];
    for (const text of words) {
      expect(text).not.toMatch(/\bAI (decides|maps|merges|chose|picked)\b/i);
      expect(text).not.toMatch(/grain|wrong kind of record|contacts file/i);
      expect(text).not.toMatch(/\d+\s*%/);
    }
  });
});
