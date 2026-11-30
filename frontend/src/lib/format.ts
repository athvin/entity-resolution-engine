/**
 * Formatters for the two things the app used to print raw: a timestamp and an
 * identifier.
 *
 * Both follow the rule the redesign set (design doc §3.3): what a person reads
 * comes first, and the exact value stays one step away. Neither function
 * decides where that exact value goes. The caller keeps the ISO string in a
 * `title` or a `<time dateTime>`, and the full id behind a copy control.
 *
 * `now` is a parameter, never read from the clock in here, so the output is a
 * pure function of its arguments: testable without fake timers, and identical
 * on the server render and the first client render when the caller passes one
 * value to both.
 */

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

const MONTHS = [
  "Jan",
  "Feb",
  "Mar",
  "Apr",
  "May",
  "Jun",
  "Jul",
  "Aug",
  "Sep",
  "Oct",
  "Nov",
  "Dec",
] as const;

function plural(n: number, unit: string): string {
  return `${String(n)} ${unit}${n === 1 ? "" : "s"} ago`;
}

/**
 * When something happened, the way a colleague would say it.
 *
 * - under a minute: "just now"
 * - under an hour: "4 minutes ago"
 * - under a day: "3 hours ago"
 * - under a week: "yesterday", "3 days ago"
 * - older: a UTC calendar date with its year, "23 Sep 2026"
 *
 * The year is always there on a calendar date. Dropping it for "this year"
 * reads a little lighter, and makes the same record render differently on the
 * first of January: every visual baseline holding a date would go stale
 * overnight, for a change nobody made.
 *
 * A time in the future (clock skew between the lake and the browser is the
 * real case) reads "just now", never "in 3 minutes": the app shows things that
 * happened, and a negative age is a clock disagreement, not a prediction.
 *
 * Anything that is not a parseable timestamp returns an em dash. A fabricated
 * date is the worst available answer.
 */
export function relativeTime(iso: string | null | undefined, now: Date): string {
  if (typeof iso !== "string") return "—";
  const then = Date.parse(iso);
  if (Number.isNaN(then)) return "—";
  const age = now.getTime() - then;
  if (age < MINUTE) return "just now";
  if (age < HOUR) return plural(Math.floor(age / MINUTE), "minute");
  if (age < DAY) return plural(Math.floor(age / HOUR), "hour");
  const days = Math.floor(age / DAY);
  if (days === 1) return "yesterday";
  if (days < 7) return plural(days, "day");
  const date = new Date(then);
  return `${String(date.getUTCDate())} ${MONTHS[date.getUTCMonth()] ?? ""} ${String(date.getUTCFullYear())}`;
}

/**
 * The tail of an identifier, for a row that needs to tell two apart at a
 * glance.
 *
 * The tail, not the head: the ids here are ULIDs, whose leading characters are
 * a timestamp, so ten runs from one afternoon share a prefix and differ only
 * at the end. An id already at or under `length` is returned whole.
 */
export function shortId(id: string, length = 8): string {
  return id.length <= length ? id : id.slice(-length);
}

/**
 * An attribute's value as a person reads it, for a cell that shows one.
 *
 * - a flag says "yes" or "no", where the record holds `true` or `false`;
 * - a date that carries a time ("2026-09-20T00:00:00Z") reads as a relative
 *   time; a plain calendar date such as a birth date is left exactly as it is,
 *   because "56 years ago" is not what anyone means by a date of birth;
 * - everything else, and anything that is not what its kind expects, is
 *   returned untouched. This never guesses.
 *
 * The caller keeps the raw value one step away, in a `title`.
 */
export function attributeValue(kind: "text" | "date" | "flag", value: string, now: Date): string {
  if (kind === "flag") {
    if (value === "true") return "yes";
    if (value === "false") return "no";
    return value;
  }
  if (kind === "date" && /^\d{4}-\d{2}-\d{2}T/.test(value)) {
    const shown = relativeTime(value, now);
    return shown === "\u2014" ? value : shown;
  }
  return value;
}
