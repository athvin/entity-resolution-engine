"use client";

import { Check, Sparkles } from "lucide-react";

import { Button } from "@/components/ui/button";
import type {
  SurvivorshipRuleSuggestion,
  SurvivorshipSuggestion,
} from "@/lib/query/survivorship-suggest";

export interface SurvivorshipSuggestionsProps {
  suggestion: SurvivorshipSuggestion | undefined;
  pending: boolean;
  failure: string | null;
  /** Whether accepting is allowed (an admin edits the config). */
  editable: boolean;
  /** The editor's chains now, to tell an accepted suggestion from an open one. */
  chains: Record<string, string[]>;
  /** The editor's trust ranks now. */
  ranks: Record<string, number> | null;
  onAsk: () => void;
  onAcceptRule: (attribute: string, chain: string[]) => void;
  onAcceptTrust: (ranks: Record<string, number>) => void;
}

function sameChain(a: string[] | undefined, b: string[]): boolean {
  return a !== undefined && a.length === b.length && a.every((rule, i) => rule === b[i]);
}

function Chain({ rules, testId }: { rules: string[]; testId: string }) {
  return (
    <span className="font-mono text-xs break-all" data-testid={testId}>
      {rules.length > 0 ? rules.join(" › ") : "—"}
    </span>
  );
}

function RuleRow({
  rule,
  accepted,
  editable,
  onAccept,
}: {
  rule: SurvivorshipRuleSuggestion;
  accepted: boolean;
  editable: boolean;
  onAccept: () => void;
}) {
  return (
    <li
      className="flex flex-col gap-1 border-b pb-2 last:border-0 last:pb-0"
      data-testid={`suggest-rule-${rule.attribute}`}
    >
      <div className="flex flex-wrap items-center gap-x-2 gap-y-1 text-sm">
        <code className="font-medium">{rule.attribute}</code>
        <span className="text-muted-foreground text-xs tabular-nums">
          {(rule.confidence * 100).toFixed(0)}% sure
        </span>
        {accepted ? (
          <span
            className="ml-auto flex items-center gap-1 text-xs"
            data-testid={`suggest-rule-${rule.attribute}-accepted`}
          >
            <Check className="size-3.5" aria-hidden />
            In your draft
          </span>
        ) : editable ? (
          <Button
            variant="outline"
            size="sm"
            className="ml-auto"
            onClick={onAccept}
            data-testid={`suggest-rule-${rule.attribute}-accept`}
          >
            Accept
          </Button>
        ) : null}
      </div>
      <div className="flex flex-wrap items-baseline gap-x-2 text-xs">
        <span className="text-muted-foreground">Now</span>
        <Chain rules={rule.current} testId={`suggest-rule-${rule.attribute}-current`} />
        <span className="text-muted-foreground">Suggested</span>
        <Chain rules={rule.suggested} testId={`suggest-rule-${rule.attribute}-suggested`} />
      </div>
      <p className="text-muted-foreground text-xs">{rule.reason}</p>
    </li>
  );
}

/**
 * The survivorship suggestion (#1617), beside the rules it would change.
 *
 * **A diff, accepted part by part.** Each attribute shows the chain it has and
 * the chain suggested, with the reason in numbers; Accept puts that one chain
 * into the draft, and the preview beside the editor then shows what it does to
 * real golden records. The trust order is accepted the same way, on its own.
 * Nothing here publishes — that is still the studio's Publish.
 */
export function SurvivorshipSuggestions({
  suggestion,
  pending,
  failure,
  editable,
  chains,
  ranks,
  onAsk,
  onAcceptRule,
  onAcceptTrust,
}: SurvivorshipSuggestionsProps) {
  const trust = suggestion?.trust ?? null;
  const trustAccepted =
    trust !== null &&
    ranks !== null &&
    trust.order.every((place) => ranks[place.source] === place.rank);
  return (
    <div className="flex flex-col gap-3" data-testid="survivorship-suggestions">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
        <Button
          variant="outline"
          size="sm"
          disabled={pending}
          onClick={onAsk}
          data-testid="survivorship-suggest"
        >
          <Sparkles aria-hidden />
          {pending ? "Reading your sources…" : "Suggest from the data"}
        </Button>
        <span className="text-muted-foreground text-xs">
          Reads how full, valid and consistent each source is — never the values.
        </span>
      </div>
      {failure !== null && (
        <p className="text-xs" role="alert" data-testid="survivorship-suggest-error">
          {failure}
        </p>
      )}
      {suggestion && (
        <>
          <p className="text-muted-foreground text-xs" data-testid="survivorship-suggest-source">
            {suggestion.ai_status === "answered"
              ? `From the statistics and ${suggestion.model ?? "the model"}.`
              : (suggestion.ai_detail ?? "From the sources' statistics alone.")}
          </p>
          {suggestion.rules.length === 0 && trust === null ? (
            <p className="text-muted-foreground text-sm" data-testid="survivorship-suggest-none">
              Nothing to change: where your sources disagree, the rules you have already pick the
              value the others agree on.
            </p>
          ) : (
            <ul className="flex flex-col gap-2">
              {suggestion.rules.map((rule) => (
                <RuleRow
                  key={rule.attribute}
                  rule={rule}
                  accepted={sameChain(chains[rule.attribute], rule.suggested)}
                  editable={editable}
                  onAccept={() => {
                    onAcceptRule(rule.attribute, rule.suggested);
                  }}
                />
              ))}
            </ul>
          )}
          {trust !== null && (
            <div className="flex flex-col gap-1 text-sm" data-testid="suggest-trust">
              <div className="flex flex-wrap items-center gap-x-2">
                <span className="font-medium">Source trust</span>
                {trustAccepted ? (
                  <span
                    className="ml-auto flex items-center gap-1 text-xs"
                    data-testid="suggest-trust-accepted"
                  >
                    <Check className="size-3.5" aria-hidden />
                    In your draft
                  </span>
                ) : editable ? (
                  <Button
                    variant="outline"
                    size="sm"
                    className="ml-auto"
                    onClick={() => {
                      onAcceptTrust(
                        Object.fromEntries(trust.order.map((place) => [place.source, place.rank])),
                      );
                    }}
                    data-testid="suggest-trust-accept"
                  >
                    Accept
                  </Button>
                ) : null}
              </div>
              <ol className="flex flex-col gap-0.5 text-xs">
                {trust.order.map((place) => (
                  <li key={place.source} className="tabular-nums">
                    {place.rank}. <code>{place.source}</code>
                    {place.current_rank !== null && place.current_rank !== place.rank && (
                      <span className="text-muted-foreground"> (now {place.current_rank})</span>
                    )}
                  </li>
                ))}
              </ol>
              <p className="text-muted-foreground text-xs">{trust.reason}</p>
            </div>
          )}
        </>
      )}
    </div>
  );
}
