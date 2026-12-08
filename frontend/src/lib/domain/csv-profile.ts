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

/** A small CSV parser: quoted fields, embedded commas/newlines, CRLF. */
export function parseCsv(text: string, maxRows = 200): string[][] {
  const rows: string[][] = [];
  let row: string[] = [];
  let field = "";
  let inQuotes = false;
  for (let i = 0; i < text.length; i += 1) {
    const char = text[i] ?? "";
    if (inQuotes) {
      if (char === '"') {
        if (text[i + 1] === '"') {
          field += '"';
          i += 1;
        } else {
          inQuotes = false;
        }
      } else {
        field += char;
      }
    } else if (char === '"') {
      inQuotes = true;
    } else if (char === ",") {
      row.push(field);
      field = "";
    } else if (char === "\n" || char === "\r") {
      if (char === "\r" && text[i + 1] === "\n") i += 1;
      row.push(field);
      field = "";
      if (row.some((value) => value !== "")) rows.push(row);
      row = [];
      if (rows.length > maxRows) break;
    } else {
      field += char;
    }
  }
  if (field !== "" || row.length > 0) {
    row.push(field);
    if (row.some((value) => value !== "")) rows.push(row);
  }
  return rows;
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
