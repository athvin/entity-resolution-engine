import { shapeOf } from "@/lib/schema-ai/redact";

/**
 * A CSV sample's statistics, as `POST …/source-analysis` takes them (#1614).
 *
 * **The file never leaves the browser at this step**, and this module keeps
 * that true: every field is a rate, a length or a value SHAPE (`a.a@a.a`, never
 * `jane.doe@acme.com`). er-server re-shapes the shapes anyway, so a bug here
 * that put a value in `shapes` would still not reach the model, but the
 * browser is the first line, not the only one.
 */
export interface SampleColumn {
  name: string;
  /** 0–1: rows where the column is present and not blank. */
  fill_rate: number;
  /** 0–1: distinct populated values over populated ones — counted exactly,
   * over the SAMPLE, which is what the wizard has. */
  distinct_ratio: number | null;
  shapes: string[];
  parses_as_integer: number | null;
  parses_as_number: number | null;
  parses_as_date: number | null;
  parses_as_timestamp: number | null;
  length_avg: number | null;
  length_max: number | null;
  /** 0–1: values with leading or trailing whitespace. */
  padded_share: number | null;
}

export interface SourceSample {
  row_count: number;
  columns: SampleColumn[];
}

/** er-server's own bounds, mirrored so a wide file is cut here, not refused. */
export const MAX_SAMPLE_COLUMNS = 80;
const SHAPES_PER_COLUMN = 4;

const INTEGER = /^[+-]?\d+$/;
const DATE = /^(\d{4}-\d{1,2}-\d{1,2}|\d{1,2}\/\d{1,2}\/\d{2,4})$/;
const TIMESTAMP = /^\d{4}-\d{1,2}-\d{1,2}[ T]\d{1,2}:\d{2}/;

function rate(part: number, whole: number, places = 3): number | null {
  if (whole <= 0) return null;
  const scale = 10 ** places;
  return Math.round((part / whole) * scale) / scale;
}

/**
 * Describe each column of a parsed sample (`header` + `rows`, as the wizard
 * holds them) without carrying any of its values.
 */
export function sampleOf(header: string[], rows: string[][]): SourceSample {
  const columns = header.slice(0, MAX_SAMPLE_COLUMNS).map((rawName, index): SampleColumn => {
    const raw = rows.map((row) => row[index] ?? "");
    const populated = raw.filter((value) => value.trim() !== "");
    const trimmed = populated.map((value) => value.trim());
    const counts = new Map<string, number>();
    for (const value of trimmed) {
      const shape = shapeOf(value);
      if (shape !== "") counts.set(shape, (counts.get(shape) ?? 0) + 1);
    }
    const shapes = [...counts.entries()]
      .sort((a, b) => b[1] - a[1])
      .slice(0, SHAPES_PER_COLUMN)
      .map(([shape]) => shape);
    const lengths = trimmed.map((value) => value.length);
    const n = trimmed.length;
    const count = (test: (value: string) => boolean) => trimmed.filter(test).length;
    return {
      name: rawName.trim(),
      fill_rate: rate(n, raw.length, 2) ?? 0,
      distinct_ratio: rate(new Set(trimmed).size, n),
      shapes,
      parses_as_integer: rate(
        count((v) => INTEGER.test(v)),
        n,
      ),
      parses_as_number: rate(
        count((v) => v !== "" && Number.isFinite(Number(v))),
        n,
      ),
      parses_as_date: rate(
        count((v) => DATE.test(v)),
        n,
      ),
      parses_as_timestamp: rate(
        count((v) => TIMESTAMP.test(v)),
        n,
      ),
      length_avg: n === 0 ? null : Math.round((lengths.reduce((a, b) => a + b, 0) / n) * 10) / 10,
      length_max: n === 0 ? null : Math.max(...lengths),
      padded_share: rate(populated.filter((value) => value !== value.trim()).length, n, 2),
    };
  });
  return { row_count: rows.length, columns };
}
