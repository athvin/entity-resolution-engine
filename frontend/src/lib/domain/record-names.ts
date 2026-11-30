import { displayName, type EntityType } from "./attributes";

/**
 * Names for a list of record keys: the pure half of putting a person's or a
 * company's name on a row that only carries `crm:C-1000`.
 *
 * The records endpoint takes repeated `key` parameters and keeps the first 50
 * unique ones, dropping the rest without an error. So a lookup for more than
 * 50 keys has to be split by the caller, or the tail of the list silently gets
 * no names.
 */
export const RECORD_LOOKUP_LIMIT = 50;

/**
 * Unique, non-empty keys in first-seen order, split into requests the server
 * will answer in full.
 *
 * First-seen order, not sorted: a page of reviews appended to the inbox then
 * leaves every earlier chunk's keys unchanged, so its cached answer is reused
 * and only the new tail is fetched.
 */
export function chunkRecordKeys(
  keys: readonly (string | null | undefined)[],
  size: number = RECORD_LOOKUP_LIMIT,
): string[][] {
  const unique: string[] = [];
  const seen = new Set<string>();
  for (const key of keys) {
    if (typeof key !== "string" || key === "" || seen.has(key)) continue;
    seen.add(key);
    unique.push(key);
  }
  const chunks: string[][] = [];
  for (let start = 0; start < unique.length; start += size) {
    chunks.push(unique.slice(start, start + size));
  }
  return chunks;
}

/** One name per record key, leaving out records that have no name to show. */
export function namesByKey(
  records: readonly { record_key: string; attributes: Record<string, unknown> }[],
  entityType: EntityType,
): Map<string, string> {
  const names = new Map<string, string>();
  for (const record of records) {
    const name = displayName(record.attributes, entityType);
    if (name !== "") names.set(record.record_key, name);
  }
  return names;
}

/**
 * The line that titles a pair: both names, or one when they are the same, or
 * an empty string when neither is known yet.
 *
 * Two records that agree on the name are the common case in a review queue
 * (that is why they scored close), and printing "Meridian Supply · Meridian
 * Supply" on every row says nothing twice.
 */
export function pairTitle(nameA: string | undefined, nameB: string | undefined): string {
  const a = nameA ?? "";
  const b = nameB ?? "";
  if (a === "" && b === "") return "";
  if (a === b) return a;
  if (a === "") return b;
  if (b === "") return a;
  return `${a} · ${b}`;
}
