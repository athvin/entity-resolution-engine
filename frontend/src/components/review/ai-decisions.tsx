"use client";

import { useState } from "react";
import { Check, Sparkles, Undo2, X } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { Skeleton } from "@/components/ui/skeleton";
import { BffRequestError } from "@/lib/api/client";
import { useAiDecisions, useUndoAiDecision, type AiDecision } from "@/lib/query/ai-review";
import { cn } from "@/lib/utils";
import { useDatasetSlug } from "@/lib/use-dataset-slug";

/** The resolution, in the decision buttons' words and glyphs. */
const RESOLVED = {
  match: { glyph: Check, words: "same entity" },
  no_match: { glyph: X, words: "different entities" },
} as const;

function resolutionOf(decision: AiDecision) {
  const key = decision.resolution === "no_match" ? "no_match" : "match";
  return RESOLVED[key];
}

function when(iso: string): string {
  const date = new Date(iso);
  return Number.isNaN(date.getTime()) ? iso : date.toLocaleString();
}

export interface AiDecisionRowProps {
  decision: AiDecision;
  canUndo: boolean;
  busy: boolean;
  failure: string | null;
  onUndo: () => void;
}

/**
 * One decision the model made under the dataset's review policy (#1613).
 *
 * **Attributed and reversible, and the copy says both.** "Decided by AI" and
 * the model's name lead, because a reader has to know this was not a person;
 * the model's own reasoning and confidence follow, because that is what a
 * person judges it by; and Undo sits beside it, because a decision nobody can
 * take back is not one a tenant should let a model make.
 */
export function AiDecisionRow({ decision, canUndo, busy, failure, onUndo }: AiDecisionRowProps) {
  const { glyph: Glyph, words } = resolutionOf(decision);
  const undone = decision.overridden_at !== null;
  return (
    // Undone is said in words below and drawn as a dashed edge — never by
    // fading the card, which takes its text under the contrast floor.
    <Card
      className={cn(undone && "border-dashed")}
      data-testid={`ai-decision-${decision.review_id}`}
    >
      <CardContent className="flex flex-col gap-2 p-3">
        <div className="flex flex-wrap items-center gap-x-2 gap-y-1 text-sm">
          <Sparkles className="size-3.5 shrink-0" aria-hidden />
          <span className="font-medium" data-testid="ai-decision-label">
            Decided by AI
          </span>
          <span className="flex items-center gap-1" data-testid="ai-decision-resolution">
            <Glyph className="size-3.5 shrink-0" aria-hidden />
            {words}
          </span>
          {decision.confidence !== null ? (
            <span
              className="bg-secondary text-secondary-foreground ml-auto rounded-full px-2 py-0.5 text-xs tabular-nums"
              data-testid="ai-decision-confidence"
            >
              {(decision.confidence * 100).toFixed(0)}% sure
            </span>
          ) : null}
        </div>
        <p className="font-mono text-xs break-all" data-testid="ai-decision-pair">
          {decision.rec_a_key} · {decision.rec_b_key}
        </p>
        <p className="text-muted-foreground text-sm" data-testid="ai-decision-reasoning">
          {decision.reasoning ?? "The model gave no reason."}
        </p>
        <div className="text-muted-foreground flex flex-wrap items-center gap-x-2 gap-y-1 text-xs">
          {/* The model is named on every decision: a decision that does not
              say whose it is cannot be checked or argued with later. */}
          <span data-testid="ai-decision-model">{decision.model}</span>
          <span aria-hidden>·</span>
          <span>{when(decision.created_at)}</span>
          {undone ? (
            <span className="ml-auto" data-testid="ai-decision-undone">
              Undone by {decision.overridden_by ?? "a person"} — back in the queue
            </span>
          ) : canUndo ? (
            <Button
              variant="outline"
              size="sm"
              className="ml-auto"
              disabled={busy}
              onClick={onUndo}
              data-testid="ai-decision-undo"
            >
              <Undo2 aria-hidden />
              {busy ? "Undoing…" : "Undo"}
            </Button>
          ) : null}
        </div>
        {failure !== null ? (
          <span className="text-xs font-medium" role="alert" data-testid="ai-decision-error">
            {failure}
          </span>
        ) : null}
      </CardContent>
    </Card>
  );
}

/**
 * The review screen's "Decided by AI" tab: every pair the model resolved under
 * the dataset's `review.ai` policy, newest first, each with its reasoning and
 * an Undo. What the model LEFT for people is in the inbox, with its answer
 * shown beside the pair.
 */
export function AiDecisions({ org, isSteward }: { org: string; isSteward: boolean }) {
  const ds = useDatasetSlug();
  const decisions = useAiDecisions(org, ds);
  const undo = useUndoAiDecision(org, ds);
  const [failures, setFailures] = useState<Record<string, string>>({});
  const rows = (decisions.data?.pages ?? []).flatMap((page) => page.items);

  return (
    <div className="flex flex-col gap-3" data-testid="ai-decisions">
      <p className="text-muted-foreground text-sm">
        Pairs the AI decided under this dataset&apos;s review policy. Undo puts a pair back in the
        queue for a person, and the AI will not decide it again.
      </p>
      {decisions.isPending ? (
        <Skeleton className="h-40 w-full" />
      ) : decisions.isError ? (
        <Card>
          <CardContent className="p-6 text-sm" role="alert" data-testid="ai-decisions-error">
            The AI&apos;s decisions could not be loaded.
          </CardContent>
        </Card>
      ) : rows.length === 0 ? (
        <Card>
          <CardContent
            className="text-muted-foreground p-8 text-center text-sm"
            data-testid="ai-decisions-empty"
          >
            The AI has not decided any pairs here. It decides only when the dataset&apos;s config
            sets <code>review.ai.mode</code> to <code>decide</code> and AI is on for your
            organization.
          </CardContent>
        </Card>
      ) : (
        rows.map((decision) => (
          <AiDecisionRow
            key={decision.id}
            decision={decision}
            canUndo={isSteward}
            busy={undo.isPending && undo.variables === decision.review_id}
            failure={failures[decision.review_id] ?? null}
            onUndo={() => {
              setFailures((current) =>
                Object.fromEntries(
                  Object.entries(current).filter(([review]) => review !== decision.review_id),
                ),
              );
              undo.mutate(decision.review_id, {
                onError: (error) => {
                  setFailures((current) => ({
                    ...current,
                    [decision.review_id]:
                      error instanceof BffRequestError ? error.message : "could not undo it",
                  }));
                },
              });
            }}
          />
        ))
      )}
      {decisions.hasNextPage && (
        <Button
          variant="outline"
          onClick={() => void decisions.fetchNextPage()}
          disabled={decisions.isFetchingNextPage}
        >
          Load more
        </Button>
      )}
    </div>
  );
}
