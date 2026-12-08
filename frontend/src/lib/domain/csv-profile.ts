/**
 * Browser-side CSV profiling for the new-source wizard. Only column names
 * are sent for the initial mapping proposal. Sample rows stay local.
 */

export interface ColumnProfile {
  name: string;
  fillRate: number;
  samples: string[];
}

/** The canonical attributes a PERSON source's columns map onto (config `columns:` keys). */
export const CANONICAL_ATTRIBUTES = [
  "given_name",
  "family_name",
  "email",
  "phone",
  "address_line",
  "addr_city",
  "addr_region",
  "addr_postal",
  "birth_date",
] as const;

/** The canonical attributes an ACCOUNT/Org source's columns map onto (mirrors the
 * backend `ACCOUNT_CANONICAL_ATTRIBUTES`). */
export const ACCOUNT_CANONICAL_ATTRIBUTES = [
  "company_name",
  "domain",
  "phone",
  "addr_street",
  "addr_city",
  "addr_region",
  "addr_postal",
] as const;

export type CanonicalAttribute =
  (typeof CANONICAL_ATTRIBUTES)[number] | (typeof ACCOUNT_CANONICAL_ATTRIBUTES)[number];

/** The two tenant entity types (mirrors the backend `EntityType` discriminator). */
export type EntityType = "person" | "account";

/** The canonical source-mapping attributes for an org's entity type (Person default). */
export function canonicalAttributes(
  entityType: EntityType = "person",
): readonly CanonicalAttribute[] {
  return entityType === "account" ? ACCOUNT_CANONICAL_ATTRIBUTES : CANONICAL_ATTRIBUTES;
}

const PREVIEW_ROWS = 200;
const READ_BYTES = 64 * 1024;

class CsvSample {
  readonly rows: string[][] = [];
  private row: string[] = [];
  private field = "";
  private quote: "outside" | "inside" | "after" = "outside";

  private readonly maxRows: number;

  constructor(maxRows: number) {
    this.maxRows = maxRows;
  }

  /** A quote at a chunk boundary can close a field or start an escaped pair. */
  append(text: string): boolean {
    for (const char of text) {
      if (char === '"') {
        if (this.quote === "after") this.field += '"';
        this.quote = this.quote === "inside" ? "after" : "inside";
        continue;
      }
      if (this.quote === "after") this.quote = "outside";
      if (this.quote === "outside" && char === ",") {
        this.row.push(this.field);
        this.field = "";
      } else if (this.quote === "outside" && (char === "\r" || char === "\n")) {
        // The LF after a CR outside quotes produces an empty row, which is discarded.
        this.endRow();
        if (this.rows.length > this.maxRows) return true; // Header plus data rows.
      } else {
        this.field += char;
      }
    }
    return false;
  }

  endRow(): void {
    this.row.push(this.field);
    if (this.row.some((value) => value !== "")) this.rows.push(this.row);
    this.row = [];
    this.field = "";
  }
}

export function parseCsv(text: string, maxRows = PREVIEW_ROWS): string[][] {
  const sample = new CsvSample(maxRows);
  if (!sample.append(text)) sample.endRow();
  return sample.rows;
}

/** Read whole records for the preview. The original blob remains available for upload. */
export async function readCsvSample(
  file: Blob,
  isCurrent: () => boolean = () => true,
): Promise<string[][] | null> {
  const sample = new CsvSample(PREVIEW_ROWS);
  const decoder = new TextDecoder();
  for (let offset = 0; offset < file.size; offset += READ_BYTES) {
    const bytes = await file.slice(offset, offset + READ_BYTES).arrayBuffer();
    if (!isCurrent()) return null;
    if (sample.append(decoder.decode(bytes, { stream: true }))) return sample.rows;
  }
  sample.append(decoder.decode());
  sample.endRow(); // A final record may have no terminating newline.
  return sample.rows;
}

export function profileRows(rows: string[][]): { columns: ColumnProfile[]; rowCount: number } {
  const header = rows[0];
  if (!header || header.length === 0) return { columns: [], rowCount: 0 };
  const body = rows.slice(1);
  const columns = header.map((name, index) => {
    const values = body.map((row) => row[index] ?? "").filter((value) => value.trim() !== "");
    return {
      name,
      fillRate: body.length === 0 ? 0 : values.length / body.length,
      samples: [...new Set(values)].slice(0, 3),
    };
  });
  return { columns, rowCount: body.length };
}
