import type { UnmergePreview } from "@/lib/query/reviews";

/** Describe the rules in the plan returned by Rust. */
export function splitDescription(plan: UnmergePreview): string {
  const leaving = plan.records.length;
  const anchor = plan.representative;
  const others = plan.remaining - 1;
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
