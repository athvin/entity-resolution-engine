import { clsx, type ClassValue } from "clsx";
import { extendTailwindMerge } from "tailwind-merge";

/**
 * tailwind-merge configured for Tailwind CSS v4's font-size semantics.
 *
 * In v4 a theme font size without a line-height modifier (`text-2xl`) sets
 * `line-height: var(--tw-leading, …)`, so an earlier `leading-*` still applies
 * in the real CSS. tailwind-merge 3.7.1 merged that way; 3.7.3 restored the
 * Tailwind v3 rule (a later font size drops an earlier `leading-*`) for
 * compatibility until its next major, and documents this empty override as the
 * opt-in to v4 behaviour. Without it, `CardTitle`'s `leading-none` vanishes
 * whenever a caller passes `text-2xl`, and every titled card grows 8px.
 * A modifier like `text-lg/7` still overrides `leading-*`, as it does in CSS.
 */
const twMerge = extendTailwindMerge({
  override: { conflictingClassGroups: { "font-size": [] } },
});

export function cn(...inputs: ClassValue[]) {
  return twMerge(clsx(inputs));
}
