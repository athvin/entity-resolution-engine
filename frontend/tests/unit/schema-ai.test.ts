/**
 * Value shapes, and the sample statistics built from them (#1614).
 *
 * **Redaction is the security property of the source analysis.**
 * `csv-profile.ts` states that the sample file never leaves the machine, and
 * the analysis is the one thing that sends anything derived from it anywhere.
 * If a real value escapes in a `shapes` array, a feature that answers a
 * question about column NAMES has quietly shipped customer records to a third
 * party — and nothing in the UI would show it.
 *
 * So this file is one question asked many ways: can a value be read back out
 * of what we send?
 */
import { describe, expect, it } from "vitest";

import { shapeOf } from "@/lib/schema-ai/redact";
import { sampleOf } from "@/lib/source-analysis/sample";

describe("shapes carry structure, never content", () => {
  it("collapses letters and digits", () => {
    expect(shapeOf("jane.doe@acme.com")).toBe("a.a@a.a");
    expect(shapeOf("+1 (628) 555-0101")).toBe("+9 (9) 9-9");
    expect(shapeOf("1985-03-14")).toBe("9-9-9");
  });

  it("gives two different people the same shape", () => {
    // The property that makes this safe to send: a shape identifies a FORMAT,
    // and formats are not personal.
    expect(shapeOf("jane.doe@acme.com")).toBe(shapeOf("bob.smith@globex.io"));
    expect(shapeOf("Robert")).toBe(shapeOf("Jo"));
  });

  it("collapses runs, so length does not leak", () => {
    // An uncollapsed shape would carry the length of a surname, which with a
    // rare name is close to identifying.
    expect(shapeOf("Wolfeschlegelstein")).toBe("a");
    expect(shapeOf("Li")).toBe("a");
  });

  it("keeps punctuation, because that is the actual signal", () => {
    // `a@a.a` versus `a-a-a` is what tells an email column from a phone one.
    expect(shapeOf("x@y.z")).toBe("a@a.a");
    expect(shapeOf("x-y-z")).toBe("a-a-a");
    expect(shapeOf("a.b.c.d")).toBe("a.a.a.a");
  });

  it("is idempotent, which is what lets the server re-shape without cost", () => {
    // The route re-shapes rather than trusting the client. An honest client's
    // shapes must survive that unchanged or every suggestion would be garbage.
    for (const value of ["jane@acme.com", "628-555-0101", "1985-03-14", "Acme Inc."]) {
      expect(shapeOf(shapeOf(value)), value).toBe(shapeOf(value));
    }
  });

  it("bounds the shape", () => {
    expect(shapeOf("x".repeat(500)).length).toBeLessThanOrEqual(40);
    expect(shapeOf("x-".repeat(500)).length).toBe(40);
  });

  it("survives empty and whitespace without producing a shape", () => {
    expect(shapeOf("")).toBe("");
    expect(shapeOf("   ")).toBe("");
  });

  it("treats every letter as a letter, not only ASCII", () => {
    // `José` passed through character by character would carry the name.
    expect(shapeOf("José Núñez")).toBe("a a");
    expect(shapeOf("Zoë@例え.jp")).toBe("a@a.a");
  });
});

describe("the sample statistics", () => {
  const header = ["rec_no", "fnm", "eml", "joined", " notes "];
  const rows = [
    ["1", "Ada", "ada@example.com", "2024-01-02", "  likes math "],
    ["2", "Grace", "grace@example.com", "2024-02-03", ""],
    ["3", "Ada", "ada.l@example.com", "2024-03-04", "pioneer"],
    ["4", "Alan", "", "2024-04-05", ""],
  ];
  const sample = sampleOf(header, rows);
  const sent = JSON.stringify(sample);

  it("carries no cell value anywhere in what is sent", () => {
    for (const value of [
      "Ada",
      "Grace",
      "Alan",
      "ada@example.com",
      "grace",
      "likes math",
      "pioneer",
      "2024-01-02",
    ]) {
      expect(sent, value).not.toContain(value);
    }
  });

  it("keeps the column NAMES, which are the question", () => {
    expect(sample.columns.map((c) => c.name)).toEqual(["rec_no", "fnm", "eml", "joined", "notes"]);
    expect(sample.row_count).toBe(4);
  });

  it("measures fill, distinctness and types over the sample", () => {
    const [id, given, email, joined, notes] = sample.columns;
    expect(id?.fill_rate).toBe(1);
    expect(id?.distinct_ratio).toBe(1);
    expect(id?.parses_as_integer).toBe(1);
    expect(given?.distinct_ratio).toBe(0.75);
    expect(email?.fill_rate).toBe(0.75);
    expect(email?.shapes).toEqual(["a@a.a", "a.a@a.a"]);
    expect(joined?.parses_as_date).toBe(1);
    expect(notes?.padded_share).toBe(0.5);
  });

  it("orders shapes by frequency and caps them", () => {
    const many = sampleOf(
      ["code"],
      ["A1", "B2", "C-3", "D_4", "E.5", "F/6", "G7"].map((value) => [value]),
    );
    expect(many.columns[0]?.shapes[0]).toBe("a9");
    expect(many.columns[0]?.shapes.length).toBeLessThanOrEqual(4);
  });

  it("caps the columns at er-server's bound", () => {
    const wide = sampleOf(
      Array.from({ length: 100 }, (_, i) => `c${String(i)}`),
      [],
    );
    expect(wide.columns).toHaveLength(80);
  });
});
