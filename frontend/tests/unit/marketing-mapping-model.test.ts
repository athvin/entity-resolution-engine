import { readFileSync } from "node:fs";
import { join } from "node:path";

import { describe, expect, it } from "vitest";

import { DEMO_DATASETS } from "@/components/marketing/demo/story-model";
import {
  MERIDIAN_ENTITY,
  MERIDIAN_NAME,
  MERIDIAN_SOURCES,
} from "@/components/marketing/scene/meridian";
import {
  ACCOUNTS_FOLDED,
  AI_ANSWER,
  ATTRIBUTES,
  COLUMNS,
  DATASET,
  DECOY,
  DESK_PLAYED,
  DESK_START,
  FILES,
  FILE_TEXT,
  FINER_GRAIN_RATIO,
  FINER_GRAIN_RATIO_WITH_EVIDENCE,
  GRAIN_KEY_ATTRIBUTES,
  LEFT_FOR_YOU,
  MIN_GRAIN_ROWS,
  NAME_HINT_REASON,
  PERSON_COLUMNS,
  RECORD_ID,
  ROWS,
  SHOWN_ROWS,
  accountsOf,
  aiKey,
  aiQueue,
  analysisSteps,
  attributeOf,
  canAsk,
  fileText,
  fillRate,
  finerGrainColumns,
  foldSlot,
  grainWarning,
  keyCandidates,
  keySuggestion,
  keptColumns,
  missing,
  playScript,
  ready,
  recordIdFinding,
  recordIdLine,
  reduceDesk,
  scriptedStatuses,
  shapesOf,
  shownRows,
  startFor,
  statusOf,
  type DeskAction,
  type DeskState,
} from "@/components/marketing/scene/mapping-model";
import { ACCOUNT_CANONICAL_ATTRIBUTES, parseCsv, suggestMapping } from "@/lib/domain/csv-profile";

const RUST = join(__dirname, "..", "..", "..", "rust", "crates");
const GRAIN_RS = readFileSync(join(RUST, "er-profile", "src", "rules", "grain.rs"), "utf8");
const ANALYSIS_RS = readFileSync(join(RUST, "er-server", "src", "source_analysis.rs"), "utf8");
const BASELINE_RS = readFileSync(join(RUST, "er-ai", "src", "source_analysis.rs"), "utf8");

/** A Rust string literal's text with its `\`-newline continuations folded, as the compiler folds them. */
function folded(source: string): string {
  return source.replaceAll(/\\\n\s*/g, "");
}

const run = (actions: readonly DeskAction[], from: DeskState = DESK_START) =>
  actions.reduce(reduceDesk, from);

/** Every answer the analysis gives, as the desk would receive it after one ask. */
const answered = run(analysisSteps(DESK_START));

const contacts = reduceDesk(DESK_START, { type: "file", file: "contacts" });

it("drops a file as the wizard opens it", () => {
  expect({ ...contacts, note: { kind: "start" } }).toEqual(startFor("contacts"));
});

describe("the mapping desk's dataset and files", () => {
  it("opens on Home 03's Accounts dataset and its promise", () => {
    expect(DATASET).toEqual({
      name: "Accounts",
      promise: DEMO_DATASETS[0].grainLine,
      holds: "Companies",
      noun: "account",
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
  it("opens accounts.csv as the wizard would: its header hints map nothing", () => {
    expect(suggestMapping([...COLUMNS], "account")).toEqual({});
    expect(DESK_START.mapping).toEqual({});
    expect(DESK_START.recordId).toBeNull();
  });

  // The file the grain check exists for: everything maps by its headers and
  // every id is unique, so no other check would stop it.
  it("opens contacts.csv as the wizard would: its header hints map everything", () => {
    expect(contacts.file).toBe("contacts");
    expect(contacts.mapping).toEqual({
      company_name: "company",
      domain: "website",
      phone: "phone",
      addr_street: "street",
      addr_city: "city",
      addr_region: "state",
      addr_postal: "zip",
    });
    expect(contacts.recordId).toBe("contact_id");
    expect(recordIdFinding("contact_id", "contacts")).toBeNull();
    expect(ready(contacts)).toBe(true);
    expect(keptColumns(contacts)).toEqual(["first_name", "last_name"]);
  });

  it("round-trips both files through the product's CSV parser", () => {
    const [header, ...rows] = parseCsv(FILE_TEXT);
    expect(header).toEqual([...COLUMNS]);
    expect(rows).toEqual(ROWS.map((row) => COLUMNS.map((column) => row.cells[column])));
    const [contactHeader, ...contactRows] = parseCsv(fileText(FILES.contacts));
    expect(contactHeader).toEqual([...FILES.contacts.columns]);
    expect(contactRows).toHaveLength(24);
  });

  it("carries Meridian Supply's values from the shared scene model", () => {
    const names = ROWS.filter((row) => row.entity === MERIDIAN_ENTITY).map(
      (row) => row.cells["Acct Name"],
    );
    expect(names).toContain(MERIDIAN_SOURCES[0].raw.name);
    expect(names).toContain(MERIDIAN_SOURCES[1].raw.name);
    const meridianContacts = FILES.contacts.rows.filter((row) => row.entity === MERIDIAN_ENTITY);
    for (const row of meridianContacts) {
      expect(row.cells.company).toBe(MERIDIAN_NAME);
      expect(row.cells.street).toBe(MERIDIAN_SOURCES[0].raw.address);
    }
  });

  // Meridian Supply is an account: no file on the desk carries an email (#1675).
  it("carries no email, in any column or cell", () => {
    for (const file of Object.values(FILES)) {
      for (const column of file.columns) expect(column).not.toMatch(/e-?mail/i);
      for (const row of file.rows)
        for (const value of Object.values(row.cells)) expect(value).not.toContain("@");
    }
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

  it("shows the first eight contacts, folding the same way, and counts all 24", () => {
    expect(shownRows("contacts")).toHaveLength(SHOWN_ROWS);
    expect(shownRows("contacts").map((row) => row.entity)).toEqual(
      shownRows("accounts").map((row) => row.entity),
    );
    expect(accountsOf("contacts").map((account) => account.rows.length)).toEqual([8, 6, 5, 5]);
    expect(foldSlot(5, "contacts")).toEqual({ group: 0, member: 2 });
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

  it("only places a column of the file on the desk", () => {
    expect(reduceDesk(DESK_START, { type: "place", column: "website", target: "domain" })).toBe(
      DESK_START,
    );
    expect(reduceDesk(contacts, { type: "pick", column: "Web" })).toBe(contacts);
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

describe("AI analyses, the person decides", () => {
  it("maps in the product's shape: an attribute, a column and a reason, and no score", () => {
    for (const suggestion of [...AI_ANSWER, ...FILES.contacts.answer]) {
      expect(Object.keys(suggestion).sort()).toEqual(["attribute", "column", "reason"]);
      expect(suggestion.reason.length).toBeGreaterThan(0);
      expect(suggestion.reason.length).toBeLessThanOrEqual(200);
      expect(suggestion.reason).not.toMatch(/\d+\s*%|confiden|sure/i);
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

  // er-ai's baseline: a key the statistics measured outranks anything a model says.
  it("proposes the record key from the statistics, with the baseline's own reason", () => {
    expect(keyCandidates("accounts").map((candidate) => candidate.column)).toEqual([
      "Acct ID",
      "Addr1",
    ]);
    expect(keySuggestion("accounts")).toEqual({
      column: "Acct ID",
      reason:
        "Every row has a value and 100% of them are distinct, and the name reads like an identifier.",
    });
    expect(keySuggestion("contacts")?.column).toBe("contact_id");
    // The proposal passes the wizard's own file check.
    expect(recordIdFinding("Acct ID")).toBeNull();

    const template = folded(BASELINE_RS);
    expect(template).toContain('"Every row has a value and {}% of them are distinct{}."');
    expect(template).toContain('", and the name reads like an identifier"');
    expect(template).toContain('", and its values carry digits the way codes do"');
    expect(BASELINE_RS).toContain("const KEY_FILL_MIN: f64 = 0.99;");
    expect(BASELINE_RS).toContain("const KEY_DISTINCT_MIN: f64 = 0.99;");
    expect(BASELINE_RS).toContain(`reason: "${NAME_HINT_REASON}".to_string()`);
  });

  it("fills the record id and the mapping, and leaves what it is unsure of", () => {
    expect(answered.recordId).toBe("Acct ID");
    expect(answered.recordIdReason).toContain("100% of them are distinct");
    expect(AI_ANSWER.some((s) => s.attribute === LEFT_FOR_YOU.attribute)).toBe(false);
    expect(answered.mapping[LEFT_FOR_YOU.attribute]).toBeUndefined();
    expect(statusOf(answered)).toBe(
      "AI filled 6 and suggested Acct ID as the record id: check each before you go on. It left Region for you. No grain warning. Still to do: map Region.",
    );
  });

  it("never overwrites a choice the person made, even one made while it was answering", () => {
    const mine = run([{ type: "place", column: "DBA", target: "company_name" }]);
    expect(aiQueue(mine).some((s) => s.attribute === "company_name")).toBe(false);

    const asked = reduceDesk(DESK_START, { type: "ask" });
    const queue = aiQueue(asked);
    const interrupted = run(
      [
        { type: "place", column: "DBA", target: "company_name" },
        { type: "place", column: "Owner", target: RECORD_ID },
      ],
      asked,
    );
    const key = keySuggestion("accounts");
    if (!key) throw new Error("no key");
    const after = run(
      [
        { type: "suggestKey", key },
        ...queue.map((suggestion) => ({ type: "suggest", suggestion }) as const),
      ],
      interrupted,
    );
    expect(after.mapping.company_name).toBe("DBA");
    expect(after.reasons.company_name).toBeUndefined();
    expect(after.recordId).toBe("Owner");
    expect(after.recordIdReason).toBeNull();
    expect(aiKey(after)).toBeNull();
    // Nor does it propose a column the person already used.
    const used = run([{ type: "place", column: "Acct Name", target: "addr_city" }]);
    expect(aiQueue(used).some((s) => s.column === "Acct Name")).toBe(false);
  });

  it("is offered on every file, and says when it has nothing to add", () => {
    expect(canAsk(DESK_START)).toBe(true);
    expect(canAsk(contacts)).toBe(true);
    expect(canAsk(reduceDesk(DESK_START, { type: "ask" }))).toBe(false);
    const again = run(analysisSteps(contacts), contacts);
    expect(again.mapping).toEqual(contacts.mapping);
    expect(statusOf(again)).toBe(
      "AI had nothing to add. The grain check warns that contacts.csv looks finer than one row per account. Ready: find the accounts, though the grain check warns.",
    );
  });

  it("drops a reason once the person changes what it filled", () => {
    expect(answered.reasons.domain).toBeDefined();
    const changed = reduceDesk(answered, { type: "unmap", attribute: "domain" });
    expect(changed.reasons.domain).toBeUndefined();
    const cleared = reduceDesk(answered, { type: "clearRecordId" });
    expect(cleared.recordIdReason).toBeNull();
    const replaced = reduceDesk(answered, { type: "place", column: "Addr1", target: RECORD_ID });
    expect(replaced.recordIdReason).toBeNull();
  });
});

describe("the grain check", () => {
  it("warns on contacts.csv, naming the column that repeats and the person columns", () => {
    const warning = grainWarning(contacts);
    expect(warning).toEqual({
      code: "finer_grain",
      message:
        "Source `contacts` looks finer than one row per account: `company` (company_name) repeats 6.0 rows per value (24 rows, 4 distinct), and the delivery carries person columns `first_name`, `last_name`. This dataset resolves to one golden record per account, so these rows would merge people into their account — map an export with one row per account, or resolve these rows in a person dataset.",
      evidence: ["company", "first_name", "last_name"],
      measured: { attribute: "company_name", column: "company", rows: 24, distinct: 4, ratio: 6 },
    });
    expect(statusOf(contacts)).toBe(
      "contacts.csv dropped on Accounts: its headers map every attribute and contact_id names each row once. The grain check warns that contacts.csv looks finer than one row per account.",
    );
  });

  it("warns and never blocks: the contacts still run, and merge people into accounts", () => {
    const folded = reduceDesk(contacts, { type: "fold" });
    expect(folded.folded).toBe(true);
    expect(statusOf(folded)).toBe(
      "24 rows, 4 accounts: 24 people merged into the companies they work at, as the grain check warned.",
    );
  });

  it("says nothing about accounts.csv, before or after it is mapped", () => {
    expect(grainWarning(DESK_START)).toBeNull();
    expect(grainWarning(DESK_PLAYED)).toBeNull();
    expect(finerGrainColumns(COLUMNS)).toEqual([]);
  });

  it("falls back to the person columns when nothing is measured", () => {
    const unmeasured = run(
      [
        { type: "unmap", attribute: "company_name" },
        { type: "unmap", attribute: "domain" },
      ],
      contacts,
    );
    expect(grainWarning(unmeasured)?.message).toBe(
      "This dataset resolves to one golden record per account, but this source carries person columns (`first_name`, `last_name`): it may hold one row per contact, which would merge people into their account.",
    );
    expect(grainWarning(unmeasured)?.measured).toBeNull();
  });

  // The mirror is held to the Rust it mirrors: the constants, the person
  // columns, the measured columns and the sentences.
  it("is er-profile's P015 and er-server's grain_warnings, word for word", () => {
    expect(GRAIN_RS).toContain(`pub const MIN_GRAIN_ROWS: i64 = ${String(MIN_GRAIN_ROWS)};`);
    expect(GRAIN_RS).toContain(
      `pub const FINER_GRAIN_RATIO: f64 = ${FINER_GRAIN_RATIO.toFixed(1)};`,
    );
    expect(GRAIN_RS).toContain(
      `pub const FINER_GRAIN_RATIO_WITH_EVIDENCE: f64 = ${String(FINER_GRAIN_RATIO_WITH_EVIDENCE)};`,
    );
    expect(GRAIN_RS).toContain(
      `Self::Account => &[${GRAIN_KEY_ATTRIBUTES.map((a) => `"${a}"`).join(", ")}]`,
    );
    const list = /const PERSON_COLUMNS: &\[&str\] = &\[([^\]]*)\];/.exec(GRAIN_RS)?.[1] ?? "";
    expect([...list.matchAll(/"([^"]+)"/g)].map((match) => match[1])).toEqual([...PERSON_COLUMNS]);

    const p015 = folded(GRAIN_RS);
    for (const fragment of [
      "`{column}` ({attribute}) repeats {ratio:.1} rows per value ({rows} rows, {distinct} distinct)",
      "Source `{source}` looks finer than one row per {noun}: {measured}, and the delivery carries person columns {columns}. This dataset resolves to {golden}, so these rows would merge people into their {noun} — map an export with one row per {noun}, or resolve these rows in a person dataset.",
    ])
      expect(p015).toContain(fragment);
    expect(folded(ANALYSIS_RS)).toContain(
      '"This dataset resolves to {}, but this source carries person columns ({}): it may hold one row per contact, which would merge people into their {}."',
    );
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
    expect(recordIdLine("contact_id", "contacts")).toBe("24 rows, 24 ids: each row named once.");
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

  it("plays the usual path to the end: the grain catch, the analysis, then the accounts", () => {
    expect(DESK_PLAYED.file).toBe("accounts");
    expect(DESK_PLAYED.folded).toBe(true);
    expect(DESK_PLAYED.recordId).toBe("Acct ID");
    expect(DESK_PLAYED.mapping.company_name).toBe("Acct Name");
    expect(DESK_PLAYED.mapping.addr_region).toBe("St");
    expect(keptColumns(DESK_PLAYED)).toEqual(["DBA", "Owner"]);
    const statuses = scriptedStatuses();
    expect(statuses.some((s) => s.startsWith("contacts.csv dropped on Accounts"))).toBe(true);
    expect(statuses.some((s) => s.startsWith("Caught: Company already takes Acct Name"))).toBe(
      true,
    );
    expect(playScript().at(-1)).toEqual({ type: "fold" });
  });

  // The honesty rules the inventory sets: AI suggests and a person confirms;
  // it never decides, maps by itself or merges anything; the grain check
  // warns and never blocks; and no confidence figure is printed.
  it("never claims more than the product does", () => {
    const states = [contacts, answered, DESK_PLAYED, reduceDesk(contacts, { type: "fold" })];
    const words = [
      statusOf(DESK_START),
      ...scriptedStatuses(),
      ...states.map(statusOf),
      ...AI_ANSWER.map((s) => s.reason),
    ];
    for (const text of words) {
      expect(text).not.toMatch(/\bAI (decides|maps|merges|chose|picked)\b/i);
      expect(text).not.toMatch(/grain check (blocks|stops|refuses)/i);
      expect(text).not.toMatch(/\d+\s*%\s*sure|confiden/i);
    }
  });
});
