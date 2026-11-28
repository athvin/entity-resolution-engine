/**
 * What an unmerge will do, said before anything is sent, and what it did,
 * read from the entity afterwards.
 *
 * er-server's `unmerge_entity` stages one `never` rule between each record
 * being split off and a single representative it keeps: the lexically smallest
 * member that is not being split off. So the count and the anchor are both
 * known before the request, and the preview can name them. Where the split
 * lands is not: the next reconcile re-clusters, and the larger fragment keeps
 * the entity's id. So after the job, the page reads what changed rather than
 * assuming the plan held (`departures`).
 */

/** The member the server will keep as the anchor for the never rules. */
export function representative(
  keys: readonly string[],
  marked: ReadonlySet<string>,
): string | null {
  return [...keys].filter((key) => !marked.has(key)).sort()[0] ?? null;
}

/** The sentence under the members list while records are ticked; `null` when none are. */
export function splitPreview(keys: readonly string[], marked: ReadonlySet<string>): string | null {
  const leaving = keys.filter((key) => marked.has(key)).length;
  if (leaving === 0) return null;
  const staying = keys.length - leaving;
  if (staying === 0) return "At least one record has to stay in this entity.";
  const anchor = representative(keys, marked) ?? "";
  const others = staying - 1;
  const company = others > 0 ? ` with ${String(others)} other${others === 1 ? "" : "s"}` : "";
  return leaving === 1
    ? `1 record will leave this entity. A never-match rule will keep it apart from ${anchor}, which stays${company}.`
    : `${String(leaving)} records will leave this entity. ${String(leaving)} never-match rules will keep each apart from ${anchor}, which stays${company}.`;
}

/** The keys `before` held that `after` does not, in their old order. */
export function departures(before: readonly string[], after: readonly string[]): string[] {
  const now = new Set(after);
  return before.filter((key) => !now.has(key));
}

/** The keys `after` holds that `before` did not, in their new order. */
export function arrivals(before: readonly string[], after: readonly string[]): string[] {
  const then = new Set(before);
  return after.filter((key) => !then.has(key));
}
