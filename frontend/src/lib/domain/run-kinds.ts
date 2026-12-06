/**
 * What "Run now" can start, incremental first — the everyday choice.
 *
 * Shared because two surfaces offer it: the Runs page's split button and the
 * ⌘K palette. A second copy of this list would be a second place for the
 * `skip_ingest` on a full re-resolution to be forgotten, and the two surfaces
 * would start the same-named run differently.
 *
 * `run_all_full` passes `skip_ingest: true`: the corpus is already in the lake,
 * and re-ingesting to re-resolve it would append a second delivery of rows
 * whose content has not changed.
 */
export interface RunKind {
  readonly kind: string;
  readonly label: string;
  readonly params: Record<string, unknown>;
}

export const RUN_KINDS: readonly RunKind[] = [
  { kind: "run_all_incremental", label: "Incremental run", params: {} },
  { kind: "run_all_full", label: "Full re-resolution", params: { skip_ingest: true } },
  { kind: "correct", label: "Correction pass", params: {} },
];

const JOB_KIND_LABELS: Readonly<Record<string, string>> = {
  ...Object.fromEntries(RUN_KINDS.map((entry) => [entry.kind, entry.label])),
  train: "Model training",
  apply_corrections: "Apply decisions",
  provision: "Provisioning",
  // The kinds a schedule can start that "Run now" does not offer. Named here
  // so the Schedules screen and the runs list call them the same thing.
  extract: "Salesforce pull",
  profile: "Data profile",
  lake_maintain: "Storage maintenance",
  // A destination's delivery (#1607): after a run, on its cron, or by hand.
  deliver: "Result delivery",
};

/**
 * What a job is, in the words the "Run now" menu already uses, for anywhere a
 * job is named to a person: the active strip, the jobs table, a run's page.
 *
 * The kinds a person can start take the exact label they picked from the menu,
 * so a run is called the same thing where it is started and where it is
 * watched. A kind this list does not know is made readable (underscores to
 * spaces, first letter capitalised) and never given an invented name. The
 * caller keeps the raw kind in a `title`.
 */
export function jobKindLabel(kind: string): string {
  const known = JOB_KIND_LABELS[kind];
  if (known !== undefined) return known;
  const words = kind.replace(/_+/g, " ").trim();
  return words.length === 0 ? kind : words.charAt(0).toUpperCase() + words.slice(1);
}
