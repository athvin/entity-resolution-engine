import { describe, expect, it } from "vitest";
import { parse } from "yaml";

import publicDoc from "@/lib/api/openapi.public.json";
import { MERIDIAN_SOURCES } from "@/components/marketing/scene/meridian";
import {
  AI_ANSWER,
  AI_OPS,
  AI_SILENT_ON,
  DESK_START,
  EXTENSION_PATTERN,
  FIELDS,
  FORM_START,
  MAX_RULES,
  PREVIEW_CALL,
  ROWS,
  SAMPLE,
  applyRule,
  buildRule,
  draftYaml,
  findingsOf,
  formValues,
  longestStatuses,
  outcomeOf,
  playScript,
  previewOf,
  previewSummary,
  profileOf,
  reduceDesk,
  requestBody,
  sentFor,
  standardize,
  stepsOf,
  suggestionsOf,
  transformsYaml,
  type DeskAction,
  type DeskState,
  type FieldKey,
} from "@/components/marketing/scene/prep-model";
import { BUILDER_OPS, suggestedRules } from "@/lib/domain/transform-rules";

type Schema = { required?: string[]; properties?: Record<string, unknown> };
const doc = publicDoc as unknown as {
  paths: Record<
    string,
    Record<string, { requestBody?: { content: Record<string, { schema: Schema }> } }>
  >;
  components: { schemas: Record<string, Schema> };
};

const play = (...actions: DeskAction[]) => actions.reduce(reduceDesk, DESK_START);
const FIELD_KEYS: FieldKey[] = ["company_name", "phone", "addr_street"];

describe("the file", () => {
  it("carries Meridian's own raw values, and no email: an account has none (#1675)", () => {
    const [salesforce, csv, api] = MERIDIAN_SOURCES;
    const cells = ROWS.map((row) => row.cells);
    for (const source of [salesforce, csv, api]) {
      expect(cells).toContainEqual({
        company_name: source.raw.name,
        phone: source.raw.phone,
        addr_street: source.raw.address,
      });
    }
    expect(JSON.stringify(ROWS)).not.toContain("@");
  });
});

/*
 * Every figure below was produced by DuckDB running the product's SQL over
 * this file: the delivery profile's `shape_arm` and `top_values`, the
 * `TransformRule::apply_sql` renderings and the account staging macros. The
 * model is held to them, so a change that drifts from the engine fails here.
 */
describe("the profile, as the delivery profile measures it", () => {
  it.each([
    ["company_name", { rows: 15, blank: 0, exact: 10, normalized: 8, lenMax: 24 }],
    ["phone", { rows: 15, blank: 1, exact: 14, normalized: 14, lenMax: 22 }],
    ["addr_street", { rows: 15, blank: 0, exact: 14, normalized: 12, lenMax: 27 }],
  ] as const)("%s", (field, want) => {
    const shape = profileOf(field);
    expect(shape.row_count).toBe(want.rows);
    expect(shape.non_null_count).toBe(want.rows);
    expect(shape.blank_count).toBe(want.blank);
    expect(shape.distinct_exact).toBe(want.exact);
    expect(shape.distinct_normalized).toBe(want.normalized);
    expect(shape.len_max).toBe(want.lenMax);
    // Nothing in it parses as a number, a date, a timestamp or a flag.
    expect([
      shape.cast_bigint,
      shape.cast_double,
      shape.cast_date,
      shape.cast_timestamp,
      shape.cast_boolean,
    ]).toEqual([0, 0, 0, 0, 0]);
  });

  it("ranks the top values by count, then by value in byte order, a blank as no value", () => {
    expect(profileOf("phone").top_values.map((top) => [top.value, top.count])).toEqual([
      ["(503) 555-0187", 2],
      [null, 1],
      ["(206) 555-0118", 1],
      ["(312) 555-0126", 1],
      ["(415) 555-0142", 1],
      ["(415) 555-0142 ext. 12", 1],
      ["+1 415 555 0199", 1],
      ["206-555-0118 x31", 1],
      ["206.555.0118", 1],
      ["415.555.0142", 1],
    ]);
    expect(profileOf("company_name").top_values.map((top) => top.value)).toEqual([
      "Fennick & Rowe Interiors",
      "Kestrel Fasteners",
      "Meridian Supply",
      "Not provided",
      "Wrenfield Pediatrics",
      "KESTREL FASTENERS",
      "MERIDIAN SUPPLY INC.",
      "Meridian Supply Co",
      "WRENFIELD PEDIATRICS",
      "Wrenfield Family Dental",
    ]);
  });
});

describe("the findings, as er-profile's column rules report them", () => {
  it("fires P004 and P005 on the company name, P005 on the street, nothing on the phone", () => {
    expect(findingsOf("company_name").map((finding) => finding.message)).toEqual([
      "`Account Name` holds placeholder values standing in for absence: `Not provided` (13%) — these compare EQUAL to each other, so map them to NULL at standardization",
      "`Account Name` has 10 distinct values but only 8 once case and spacing are normalized — 2 (20%) are variants of another, and an exact-match key puts them in different blocks",
    ]);
    expect(findingsOf("company_name").map((finding) => finding.severity)).toEqual([
      "error",
      "warning",
    ]);
    expect(findingsOf("addr_street").map((finding) => finding.code)).toEqual(["P005"]);
    expect(findingsOf("phone")).toEqual([]);
  });

  // Rust's `{:.0}` and JavaScript's toFixed disagree only on an exact half.
  it("prints no percentage that lands on an exact half", () => {
    for (const field of FIELD_KEYS) {
      for (const top of profileOf(field).top_values) {
        expect((top.share * 100) % 1).not.toBeCloseTo(0.5, 9);
      }
    }
  });
});

describe("the suggestions are the builder's own", () => {
  it.each(FIELD_KEYS)("%s", (field) => {
    const spec = FIELDS.find((candidate) => candidate.key === field);
    expect(suggestionsOf(field)).toEqual(
      suggestedRules(findingsOf(field), spec?.column ?? "", field),
    );
  });

  it("offers each field the rule its story needs", () => {
    expect(suggestionsOf("company_name").map((s) => s.id)).toEqual(["P004", "P005"]);
    expect(suggestionsOf("company_name")[0]?.rules).toEqual([
      { op: "dictionary", map: { "Not provided": "" } },
    ]);
    expect(suggestionsOf("phone").map((s) => s.id)).toEqual(["phone-punctuation"]);
    expect(suggestionsOf("addr_street").map((s) => s.id)).toEqual(["P005"]);
  });
});

describe("a rule's output and the standardized value, as the engine's SQL computes them", () => {
  const ext = { op: "regex_replace", pattern: EXTENSION_PATTERN, replacement: "" };
  it.each([
    // [field, rules, raw, steps, standardized] — each pinned from DuckDB.
    ["phone", [], "(415) 555-0142 ext. 12", [], null],
    ["phone", [ext], "(415) 555-0142 ext. 12", ["(415) 555-0142"], "+14155550142"],
    ["phone", [ext], "206-555-0118 x31", ["206-555-0118"], "+12065550118"],
    [
      "phone",
      [{ op: "strip", chars: "()-. " }],
      "+1 415 555 0199",
      ["+14155550199"],
      "+14155550199",
    ],
    ["phone", [], "+1 415 555 0199", [], "+14155550199"],
    ["phone", [], "", [], null],
    ["company_name", [], "Not provided", [], "not provided"],
    [
      "company_name",
      [{ op: "dictionary", map: { "Not provided": "" } }],
      "Not provided",
      [""],
      null,
    ],
    [
      "company_name",
      [{ op: "trim" }, { op: "lower" }, { op: "regex_replace", pattern: "\\s+", replacement: " " }],
      "WRENFIELD PEDIATRICS",
      ["WRENFIELD PEDIATRICS", "wrenfield pediatrics", "wrenfield pediatrics"],
      "wrenfield pediatrics",
    ],
    [
      "company_name",
      [{ op: "substring", start: 3, length: 7 }],
      "Meridian Supply",
      ["ridian "],
      "ridian",
    ],
    [
      "company_name",
      [{ op: "upper" }, { op: "replace", from: "&", to: "and" }],
      "Fennick & Rowe Interiors",
      ["FENNICK & ROWE INTERIORS", "FENNICK and ROWE INTERIORS"],
      "fennick and rowe interiors",
    ],
    [
      "addr_street",
      [{ op: "strip", chars: "." }],
      "18 Mercer St.",
      ["18 Mercer St"],
      "18 mercer st",
    ],
    [
      "addr_street",
      [{ op: "replace", from: "Avenue", to: "Ave" }],
      "400 Alder Avenue, Suite 2",
      ["400 Alder Ave, Suite 2"],
      "400 alder ave, suite 2",
    ],
    [
      "addr_street",
      [{ op: "regex_replace", pattern: "\\bStreet\\b", replacement: "St" }],
      "61 Pine Street",
      ["61 Pine St"],
      "61 pine st",
    ],
    [
      "addr_street",
      [{ op: "default", value: "unknown" }],
      "18 MERCER ST",
      ["18 MERCER ST"],
      "18 mercer st",
    ],
    [
      "phone",
      [{ op: "regex_replace", pattern: "\\((\\d+)\\) ", replacement: "\\1-" }],
      "(312) 555-0126",
      ["312-555-0126"],
      "+13125550126",
    ],
  ] as const)("%s %j over %j", (field, rules, raw, steps, standardized) => {
    const rulesList = rules as unknown as Record<string, unknown>[];
    expect(stepsOf(rulesList, raw)).toEqual(steps);
    const final = rulesList.length === 0 ? raw : (steps.at(-1) ?? null);
    expect(standardize(field, final)).toBe(standardized);
  });

  it("passes NULL through every rule but `default`", () => {
    expect(applyRule({ op: "lower" }, null)).toBeNull();
    expect(applyRule({ op: "default", value: "x" }, null)).toBe("x");
  });
});

describe("the preview is the endpoint's response", () => {
  it("carries every field the public contract requires", () => {
    const preview = previewOf("phone", []);
    for (const key of doc.components.schemas.TransformPreview?.required ?? []) {
      expect(preview).toHaveProperty(key);
    }
    for (const key of doc.components.schemas.TransformPreviewValue?.required ?? []) {
      expect(preview.values[0]).toHaveProperty(key);
    }
  });

  it("samples the most frequent values and says so in the builder's words", () => {
    const preview = previewOf("phone", []);
    expect(preview.values).toHaveLength(SAMPLE);
    expect(previewSummary(preview)).toBe(
      "The 10 most frequent of 14 distinct values in Phone, across 15 records.",
    );
    expect(preview.values.map((value) => value.records)).toEqual([2, 1, 1, 1, 1, 1, 1, 1, 1, 1]);
  });

  it("steps through each rule, and the final value is the last step", () => {
    const rules = [
      { op: "strip", chars: "." },
      { op: "replace", from: "Avenue", to: "Ave" },
    ];
    const preview = previewOf("addr_street", rules);
    for (const value of preview.values) {
      expect(value.steps).toHaveLength(2);
      expect(value.final_value).toBe(value.steps[1]);
    }
    expect(preview.rules).toEqual(rules);
  });
});

describe("what the rules did", () => {
  it("counts the extensions the phone rule makes readable", () => {
    expect(outcomeOf("phone", [{ op: "regex_replace", pattern: EXTENSION_PATTERN }])).toMatchObject(
      {
        changed: 2,
        nowRead: 2,
        nowBlank: 0,
      },
    );
  });

  it("counts the placeholder that stops counting as a name", () => {
    expect(
      outcomeOf("company_name", [{ op: "dictionary", map: { "Not provided": "" } }]),
    ).toMatchObject({ changed: 1, nowBlank: 1, spellingsBefore: 8, spellingsAfter: 7 });
  });

  it("says plainly when standardization already did a rule's work", () => {
    expect(outcomeOf("phone", [{ op: "strip", chars: "()-. " }]).standardizedChanged).toBe(0);
  });
});

describe("the add form", () => {
  it("opens every field on a builder operation, filled for each one", () => {
    for (const field of FIELD_KEYS) {
      expect(BUILDER_OPS.map((op) => op.op)).toContain(FORM_START[field].op);
      for (const op of BUILDER_OPS) {
        expect("rule" in buildRule(op.op, formValues(field, op.op)), `${field} ${op.op}`).toBe(
          true,
        );
      }
    }
  });

  it("keeps the builder's checks, and refuses what RE2 would", () => {
    expect(buildRule("replace", { from: "", to: "x" })).toEqual({ error: "Find is required" });
    expect(buildRule("regex_replace", { pattern: "(?=x)", replacement: "" })).toHaveProperty(
      "error",
    );
    expect(buildRule("regex_replace", { pattern: "(a)\\1", replacement: "" })).toHaveProperty(
      "error",
    );
    expect(buildRule("regex_replace", { pattern: "(", replacement: "" })).toHaveProperty("error");
  });
});

describe("AI", () => {
  it("is sent rates and shapes, never a value", () => {
    for (const field of FIELD_KEYS) {
      const sent = sentFor(field);
      for (const shape of sent.shapes) expect(shape).toMatch(/^[a9\W_ ]*$/u);
      expect(sent.shapes.length).toBeLessThanOrEqual(4);
      const said = JSON.stringify({ ...sent, name: "" });
      for (const top of profileOf(field).top_values) {
        if (top.value !== null) expect(said).not.toContain(top.value);
      }
    }
    expect(sentFor("phone").shapes).toEqual(["(9) 9-9", "(9) 9-9 a. 9", "+9 9 9 9", "9-9-9 a9"]);
  });

  it("proposes only the operations its prompt allows, for a field on the desk, with a reason from the shapes", () => {
    for (const proposal of AI_ANSWER) {
      expect(AI_OPS).toContain(proposal.rule.op);
      expect(FIELD_KEYS).toContain(proposal.attribute);
    }
    expect(AI_ANSWER[0]?.reason).toBe(
      "Shapes 9 a a and 9 a a. differ only by a full stop at the end.",
    );
    for (const shape of ["9 a a", "9 a a."]) expect(sentFor("addr_street").shapes).toContain(shape);
    expect(AI_SILENT_ON.map((field) => field.key)).toEqual(["company_name", "phone"]);
  });
});

describe("the desk", () => {
  it("plays each field's story, ending on the street read five ways instead of eight", () => {
    const end = play(...playScript());
    expect(end.field).toBe("addr_street");
    expect(end.rules.company_name).toEqual([{ op: "dictionary", map: { "Not provided": "" } }]);
    expect(end.rules.phone).toEqual([
      { op: "regex_replace", pattern: EXTENSION_PATTERN, replacement: "" },
    ]);
    expect(end.rules.addr_street).toEqual([
      { op: "strip", chars: "." },
      { op: "replace", from: "Avenue", to: "Ave" },
    ]);
    expect(end.said).toBe(
      "Added a rule to Street: Replace text. 2 rules on Street change 3 of the 10 values. Standardized, the 10 read 5 ways instead of 8.",
    );
  });

  it("opens on the company name with no rules", () => {
    expect(DESK_START.field).toBe("company_name");
    expect(DESK_START.said).toBe(
      "Company, mapped from Account Name. No rules on Company yet, so each value is standardized as delivered: the 10 read 8 ways.",
    );
  });

  it("holds four rules a field, and adds a suggestion or an AI proposal once", () => {
    let state = play({ type: "suggest", id: "P004" }, { type: "suggest", id: "P004" });
    expect(state.rules.company_name).toHaveLength(1);
    state = reduceDesk(state, { type: "suggest", id: "P005" });
    expect(state.rules.company_name).toHaveLength(MAX_RULES);
    expect(reduceDesk(state, { type: "add", rule: { op: "trim" } })).toBe(state);

    expect(play({ type: "adopt", index: 0 })).toBe(DESK_START);
    const adopted = play({ type: "ask" }, { type: "adopt", index: 0 }, { type: "adopt", index: 0 });
    expect(adopted.field).toBe("addr_street");
    expect(adopted.rules.addr_street).toHaveLength(1);
  });

  it("moves and removes a rule, and Start again clears every field", () => {
    const two = play(
      { type: "field", field: "addr_street" },
      { type: "add", rule: { op: "strip", chars: "." } },
      { type: "add", rule: { op: "lower" } },
    );
    const moved = reduceDesk(two, { type: "move", index: 1, delta: -1 });
    expect(moved.rules.addr_street.map((rule) => rule.op)).toEqual(["lower", "strip"]);
    expect(reduceDesk(moved, { type: "move", index: 0, delta: -1 })).toBe(moved);
    const removed = reduceDesk(moved, { type: "remove", index: 0 });
    expect(removed.rules.addr_street.map((rule) => rule.op)).toEqual(["strip"]);
    const reset = reduceDesk(removed, { type: "reset" });
    expect(reset.rules).toEqual(DESK_START.rules);
    expect(reset.field).toBe("company_name");
  });

  // The status line reserves its longest sentences. Walk the desk through
  // each field's form, suggestions and AI, and hold every sentence said to
  // fit the reservation.
  it("never says more than the status line reserves", () => {
    const longest = longestStatuses(1)[0]?.length ?? 0;
    const actions: DeskAction[] = [
      { type: "ask" },
      { type: "adopt", index: 0 },
      { type: "reset" },
      { type: "remove", index: 0 },
      { type: "move", index: 1, delta: -1 },
      ...FIELD_KEYS.map((field): DeskAction => ({ type: "field", field })),
      ...FIELD_KEYS.flatMap((field) =>
        suggestionsOf(field).map((s): DeskAction => ({ type: "suggest", id: s.id })),
      ),
      ...FIELD_KEYS.flatMap((field) =>
        BUILDER_OPS.map((op): DeskAction => {
          const built = buildRule(op.op, formValues(field, op.op));
          return { type: "add", rule: "rule" in built ? built.rule : { op: "trim" } };
        }),
      ),
    ];
    // Two actions deep from the start, and one from every state the usual
    // path passes through.
    const path: DeskState[] = [];
    playScript().reduce((state, action) => {
      const next = reduceDesk(state, action);
      path.push(next);
      return next;
    }, DESK_START);
    const firsts = actions.map((action) => reduceDesk(DESK_START, action));
    for (const state of [...firsts, ...path]) {
      expect(state.said.length, state.said).toBeLessThanOrEqual(longest);
      for (const action of actions) {
        const after = reduceDesk(state, action);
        expect(after.said.length, after.said).toBeLessThanOrEqual(longest);
      }
    }
  });
});

describe("the API call", () => {
  it("is the public contract's preview operation, with its body's own keys", () => {
    const operation = doc.paths[PREVIEW_CALL.operation]?.post;
    expect(operation).toBeDefined();
    const schema = operation?.requestBody?.content["application/json"]?.schema;
    const body = requestBody(DESK_START).join("\n").replace('"<the draft below>"', '""');
    const sent = JSON.parse(body) as Record<string, unknown>;
    for (const key of Object.keys(sent))
      expect(Object.keys(schema?.properties ?? {})).toContain(key);
    for (const key of schema?.required ?? []) expect(sent).toHaveProperty(key);
  });

  it("prints a draft that parses back to the desk's rules", () => {
    const end = play(...playScript());
    const parsed = parse(draftYaml(end.rules).join("\n")) as { transforms: unknown };
    expect(parsed.transforms).toEqual(
      Object.fromEntries(FIELD_KEYS.map((field) => [field, end.rules[field]])),
    );
  });

  it("shows the field on screen in full and folds the others", () => {
    const end = play(...playScript());
    const lines = transformsYaml(end);
    expect(lines.filter((line) => line.changed).map((line) => line.text)[0]).toBe("  addr_street:");
    expect(lines.map((line) => line.text)).toContain("  # company_name: 1 rule");
    expect(transformsYaml(DESK_START)).toEqual([
      { text: "# no transforms: every value as delivered", changed: false },
    ]);
  });
});
