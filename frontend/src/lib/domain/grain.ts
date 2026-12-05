/**
 * A dataset's grain: what one golden record is (#1612).
 *
 * An account dataset resolves to one golden record per account, a person
 * dataset to one per person. The grain is the dataset's entity type, fixed at
 * creation, and every source is checked against it — its record key must name
 * one row, and its rows should be about one entity each (P013–P017 in the
 * profile-findings registry). This module is the one place the app words it,
 * so the wizard, the dashboard and the findings say the same sentence.
 */

export type Grain = "person" | "account";

/** The grain of an entity type; anything unrecognised reads as person, the
 * backend's own default for a config that names none. */
export function grainOf(entityType: string | null | undefined): Grain {
  return entityType === "account" ? "account" : "person";
}

/** "One golden record per account". */
export function goldenRecordLabel(entityType: string | null | undefined): string {
  return `One golden record per ${grainOf(entityType)}`;
}

/**
 * What keys one entity at the grain, strongest first — the columns whose
 * repetition the grain check measures. Mirrors `Grain::key_attributes` in
 * `er-profile`.
 */
const KEYED_ON: Record<Grain, string> = {
  person: "email",
  account: "domain, then company name",
};

/** The sentence a source has to live up to: what one of its rows must be. */
export function grainPromise(entityType: string | null | undefined): string {
  const grain = grainOf(entityType);
  return `Every source must deliver one row per ${grain}, keyed by a column unique per ${grain}; duplicates are recognised by ${KEYED_ON[grain]}.`;
}
