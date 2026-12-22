import type { ExamplePair, SceneExample } from "./examples";
import { EvidenceBar, GoldenCard, RecordCard } from "./marks";
import { MERIDIAN_THRESHOLDS } from "./meridian";
import { decide, formatProbability, matchProbability } from "./score";
import "./dedupe-stage.css";

/** A value cleaning up in place: the original rolls away and the clean copy rolls in. */
function Roll({ from, to }: { from: string; to: string }) {
  return (
    <span className="dedupe-roll">
      <span>{from || "—"}</span>
      <span>{to || "—"}</span>
    </span>
  );
}

/** What the thresholds do with a pair's score, in the words /features/matching uses. */
function verdict(probability: number): string {
  const { autoJoin, review } = MERIDIAN_THRESHOLDS;
  switch (decide(probability, MERIDIAN_THRESHOLDS)) {
    case "join":
      return "joins on its own";
    case "review":
      return `between ${review.toFixed(2)} and ${autoJoin.toFixed(2)}, so a person decides`;
    case "separate":
      return `under ${review.toFixed(2)}, so the records stay apart`;
  }
}

/**
 * The close-up beside the home page's dedupe trail: the selected dataset's
 * three records (`examples.ts`), slowed down to one step per beat.
 * Standardize rolls each value to its clean copy; Match draws the close pair's
 * evidence and the score it adds up to; Review stamps the decision a person
 * made inside the review band; Reconcile folds the three into one entity,
 * every value naming its source.
 *
 * Every number is computed, not typed: the scores, and what the thresholds do
 * with them, come from `score.ts` over the example's weights, so the bars and
 * the total cannot disagree for any dataset.
 *
 * Static first (dedupe-stage.css): without motion, or without view-timeline
 * support, the four moments sit one under another as a storyboard. Scrubbed,
 * they share one frame on the pinned stage.
 */
export function DedupeStage({ example }: { example: SceneExample }) {
  const label = (key: string) => example.sources.find((source) => source.key === key)?.label ?? key;
  const pairName = (pair: ExamplePair) => `${label(pair.between[0])} ↔ ${label(pair.between[1])}`;
  const { close, clear } = example.pairs;
  const max = Math.max(
    ...[...close.comparisons, ...clear.comparisons].map((c) => Math.abs(c.weight)),
  );
  const closeScore = matchProbability(close.comparisons.map((c) => c.weight));
  const clearScore = matchProbability(clear.comparisons.map((c) => c.weight));
  return (
    <div className="dedupe-stage">
      <div className="dedupe-records" data-moment="standardize">
        {example.sources.map((source, index) => (
          <RecordCard
            key={source.key}
            className="dedupe-record"
            data-index={index}
            source={source.label}
            title={<Roll from={source.raw.name} to={source.clean.name} />}
            fields={example.shown.map((field) => ({
              label: field.label,
              value: <Roll from={source.raw[field.key] ?? ""} to={source.clean[field.key] ?? ""} />,
            }))}
          />
        ))}
      </div>
      {/* One group, so the decision lands under the evidence it was made on
          instead of replacing it: Review reads as a judgement of what Match
          showed, whatever height the dataset's comparisons give the card. */}
      <div className="dedupe-judgement">
        <div className="dedupe-evidence" data-moment="match">
          <p className="dedupe-pair">
            <strong>{pairName(close)}</strong>
            <span>{`${formatProbability(closeScore)}: ${verdict(closeScore)}`}</span>
          </p>
          {close.comparisons.map((comparison) => (
            <EvidenceBar
              key={comparison.field}
              label={comparison.field}
              detail={comparison.level}
              weight={comparison.weight}
              max={max}
            />
          ))}
          <p className="dedupe-clear">
            {`${pairName(clear)}: ${formatProbability(clearScore)}, ${verdict(clearScore)}`}
          </p>
        </div>
        <p className="dedupe-decision" data-moment="review">
          <strong>Accepted</strong>
          <span>{`Same ${example.kind}. The decision and its reason are recorded.`}</span>
        </p>
      </div>
      <GoldenCard
        className="dedupe-golden"
        data-moment="reconcile"
        entity={example.entity}
        title={example.name}
        fields={example.golden.map((value) => ({
          field: value.field,
          value: value.value,
          provenance: `from ${label(value.from)} · ${value.rule}`,
        }))}
      />
    </div>
  );
}
