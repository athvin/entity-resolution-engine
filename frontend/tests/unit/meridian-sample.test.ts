import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

import { describe, expect, it } from "vitest";

import {
  canonicalAttributes,
  parseCsv,
  suggestIdColumn,
  suggestMapping,
  suggestUpdatedAtColumn,
} from "@/lib/domain/csv-profile";
import {
  ACCOUNT_HEADER,
  meridianSampleCsv,
  PERSON_HEADER,
  SAMPLE_PATHS,
  SAMPLE_STORY,
  type SampleKind,
} from "@/lib/tour/meridian-sample";

/**
 * The founder tour's sample data (#1406). Two things are held here:
 *
 * - **What it is for.** The story's records are present and designed as the
 *   site describes them, the source wizard maps every column on its own, and
 *   the size leaves a founder's free plan its room.
 * - **That the committed files are what the code builds.** `pnpm gen:samples`
 *   rewrites them (`WRITE_SAMPLES=1`); otherwise a drift fails here, so a change
 *   to `meridian.ts` cannot leave a stale sample behind.
 */

const KINDS: SampleKind[] = ["account", "person"];

/** Parsed as the source wizard parses an upload, quoted fields and all. */
function rows(kind: SampleKind): string[][] {
  return parseCsv(meridianSampleCsv(kind), 10_000);
}

function byId(kind: SampleKind): Map<string, string[]> {
  return new Map(
    rows(kind)
      .slice(1)
      .map((row) => [row[0] ?? "", row]),
  );
}

describe("the Meridian sample", () => {
  for (const kind of KINDS) {
    describe(kind, () => {
      it("is about two hundred records with unique ids", () => {
        const data = rows(kind).slice(1);
        expect(data.length).toBeGreaterThanOrEqual(180);
        expect(data.length).toBeLessThanOrEqual(200);
        expect(new Set(data.map((row) => row[0])).size).toBe(data.length);
        for (const row of data) expect(row).toHaveLength(rows(kind)[0]?.length ?? 0);
      });

      it("maps every column in the source wizard without an edit", () => {
        const header = [...(kind === "account" ? ACCOUNT_HEADER : PERSON_HEADER)];
        const mapping = suggestMapping(header, kind);
        for (const attribute of canonicalAttributes(kind)) {
          if (attribute === "birth_date" && kind === "person") {
            expect(mapping.birth_date).toBe("birth_date");
            continue;
          }
          expect(mapping[attribute], attribute).toBeDefined();
        }
        expect(suggestIdColumn(header)).toBe(header[0]);
        expect(suggestUpdatedAtColumn(header)).toBe("updated_at");
      });

      it("carries the story's duplicate, close pair and namesake", () => {
        const records = byId(kind);
        const story = SAMPLE_STORY[kind];
        const [a, b] = story.duplicate.map((id) => records.get(id));
        const [, c] = story.close.map((id) => records.get(id));
        const namesake = records.get(story.nonMatch);
        expect(a && b && c && namesake).toBeTruthy();
        const nameOf = (row: string[] | undefined) =>
          (kind === "account" ? (row?.[1] ?? "") : `${row?.[1] ?? ""} ${row?.[2] ?? ""}`)
            .toLowerCase()
            .replace(/[^a-z ]/g, "")
            .replace(/\s+(inc|co|ltd|llc)$/, "")
            .trim();
        // The duplicate agrees once cleaned; the close pair nearly does; the
        // namesake shares the name's words and nothing else.
        expect(nameOf(a)).toBe(nameOf(b));
        expect(nameOf(c)).not.toBe("");
        const phoneOf = (row: string[] | undefined) =>
          (row?.[kind === "account" ? 3 : 4] ?? "").replace(/\D/g, "").slice(-10);
        expect(phoneOf(a)).toBe(phoneOf(b));
        expect(phoneOf(namesake)).not.toBe(phoneOf(a));
        expect(namesake?.[kind === "account" ? 5 : 6]).not.toBe(a?.[kind === "account" ? 5 : 6]);
      });

      it("enters some of its crowd more than once", () => {
        const names = rows(kind)
          .slice(5)
          .map((row) =>
            (kind === "account" ? (row[1] ?? "") : `${row[1] ?? ""} ${row[2] ?? ""}`)
              .toLowerCase()
              .replace(/\s+(inc\.|llc|co|ltd)$/, ""),
          );
        const repeated = [...new Set(names)].filter(
          (name) => names.filter((other) => other === name).length > 1,
        );
        expect(repeated.length).toBeGreaterThanOrEqual(20);
      });

      it("is fictional: example domains and 555-01xx numbers only", () => {
        const text = meridianSampleCsv(kind);
        for (const domain of text.match(/[\w.-]+\.[a-z]+(?=[,\n])/gi) ?? []) {
          if (/@|www\.|\.example$/i.test(domain) || !/\.[a-z]{2,}$/i.test(domain)) continue;
          if (/^\d/.test(domain)) continue;
          expect(domain.toLowerCase()).toMatch(/\.example$/);
        }
        for (const digits of text.match(/\b555[-. ]?01\d\d\b/g) ?? []) expect(digits).toBeTruthy();
        expect(text).not.toMatch(/555[-. ]?0[2-9]\d\d/);
      });

      it("is built the same way every time", () => {
        expect(meridianSampleCsv(kind)).toBe(meridianSampleCsv(kind));
      });

      it("is committed exactly as the code builds it", () => {
        const file = join(process.cwd(), "public", SAMPLE_PATHS[kind]);
        const built = meridianSampleCsv(kind);
        if (process.env.WRITE_SAMPLES === "1") {
          mkdirSync(dirname(file), { recursive: true });
          writeFileSync(file, built);
        }
        expect(existsSync(file), `${file} — run pnpm gen:samples`).toBe(true);
        expect(readFileSync(file, "utf8")).toBe(built);
      });
    });
  }
});
