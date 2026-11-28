/**
 * An entity's history, said in words from what the reconciler recorded.
 *
 * The reconciler writes one event per membership change, each with the record
 * keys it moved (`er-reconcile/src/reconcile.rs`):
 *
 * | event_type       | details                                   |
 * |------------------|-------------------------------------------|
 * | `created`        | `member_keys`                             |
 * | `member_added`   | `member_keys`                             |
 * | `member_removed` | `member_keys`, `cause: "recluster"`       |
 * | `split`          | `member_keys`, `split_from: <entity id>`  |
 * | `merged`         | `member_keys`, `merged_into: <entity id>` |
 * | `retired`        | `member_keys`                             |
 *
 * The timeline used to print the type and the run ("merged — run 01jm…"),
 * which says that something happened and nothing about what. Every sentence
 * here names the records, and the entity on the other side when there is one.
 * A type this table does not know is shown as itself rather than guessed at.
 */

interface EventLike {
  event_type: string;
  details: unknown;
}

/** How many record keys a sentence names before it says "and N more". */
const SHOWN = 3;

/** `["crm:1", "billing:2", …]` as "crm:1, billing:2 and 3 more". */
export function formatKeys(keys: readonly string[]): string {
  if (keys.length === 0) return "";
  const shown = keys.slice(0, SHOWN);
  const rest = keys.length - shown.length;
  if (rest > 0) return `${shown.join(", ")} and ${String(rest)} more`;
  if (shown.length === 1) return shown[0] ?? "";
  return `${shown.slice(0, -1).join(", ")} and ${shown.at(-1) ?? ""}`;
}

function field(details: unknown, name: string): unknown {
  return typeof details === "object" && details !== null
    ? (details as Record<string, unknown>)[name]
    : undefined;
}

function keysOf(details: unknown): string[] {
  const keys = field(details, "member_keys");
  return Array.isArray(keys) ? keys.filter((key): key is string => typeof key === "string") : [];
}

function textOf(details: unknown, name: string): string | null {
  const value = field(details, name);
  return typeof value === "string" && value !== "" ? value : null;
}

/** One history line, from the event's own details. */
export function describeEntityEvent(event: EventLike): string {
  const keys = formatKeys(keysOf(event.details));
  const many = keysOf(event.details).length > 1;
  switch (event.event_type) {
    case "created":
      return keys ? `Created with ${keys}` : "Created";
    case "member_added":
      return keys ? `${keys} joined` : "A record joined";
    case "member_removed":
      return field(event.details, "cause") === "recluster"
        ? `${keys || "A record"} left when the records were re-clustered`
        : `${keys || "A record"} left`;
    case "split": {
      const from = textOf(event.details, "split_from");
      return `Split off${from ? ` from ${from}` : ""}${keys ? `, with ${keys}` : ""}`;
    }
    case "merged": {
      const into = textOf(event.details, "merged_into");
      return `${keys || (many ? "Its records" : "Its record")} merged into ${into ?? "another entity"}`;
    }
    case "retired":
      return keys ? `Retired, after ${keys} moved to other entities` : "Retired";
    default:
      return event.event_type.replaceAll("_", " ");
  }
}
