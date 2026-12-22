import { NORA_EXAMPLE } from "../scene/examples";
import { formatProbability, matchProbability } from "../scene/score";

/** The lead contact's close pair, scored by the arithmetic every other scene uses. */
export const LEAD_CLOSE_SCORE = formatProbability(
  matchProbability(NORA_EXAMPLE.pairs.close.comparisons.map((c) => c.weight)),
);
