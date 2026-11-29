import { ViewTransition, type ReactNode } from "react";

/**
 * The navigation type a "watch" link carries (#1351). Only a link tagged with
 * it morphs: the runs table, ⌘K, a pushed route and the back button carry no
 * type, so the same named pair resolves to `none` for them and nothing moves.
 */
export const RUN_OPEN = "run-open";

/** The transition types for a link that opens a run into its page. */
export const RUN_OPEN_TYPES = [RUN_OPEN];

/** The name a run's source and its page's header share. */
export function runMorphName(jobId: string): string {
  return `run-${jobId.replace(/[^a-zA-Z0-9-]+/g, "-")}`;
}

/**
 * One end of the run morph: the card or strip a reader clicks "watch" on, and
 * the run page's header it opens into. Both ends carry the same name, so a
 * `run-open` navigation pairs them and the box travels from one to the other
 * (globals.css, `.run-morph`).
 *
 * `default="none"` keeps it still for everything else: the rail updating, the
 * strip arriving, a state chip changing. One name per page, as a duplicate
 * aborts the whole transition: the runs table's rows are never wrapped.
 */
export function RunMorph({ jobId, children }: { jobId: string; children: ReactNode }) {
  return (
    <ViewTransition
      name={runMorphName(jobId)}
      share={{ [RUN_OPEN]: "run-morph", default: "none" }}
      default="none"
    >
      {children}
    </ViewTransition>
  );
}
