/**
 * What a recommendation may answer (#1716: the prompt and the parsing live in
 * `er-ai` now; this is what the web app still needs to name).
 *
 * The verdict space is deliberately the three a steward can act on. There is
 * no "merge these entities", because the review queue resolves pairs.
 */
export const VERDICTS = ["match", "no_match", "skip"] as const;
export type Verdict = (typeof VERDICTS)[number];

export interface Recommendation {
  verdict: Verdict;
  /** The model's own confidence, 0–1. Distinct from the matcher's probability. */
  confidence: number;
  /** Short grounding text shown beside the verdict. */
  reasoning: string;
}
