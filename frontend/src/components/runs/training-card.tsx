import type { CSSProperties } from "react";
import Link from "next/link";
import { AlertTriangle, CheckCircle2 } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import type { TrainingFacts } from "@/lib/domain/task-facts";

/** How many defaulted levels show before the list folds away. */
const LEVELS_SHOWN = 4;

/**
 * What a training pass learned, from the `train` task's own counters
 * (`TrainReport` in er-cli): whether expectation–maximisation settled, how much
 * a full agreement on each field now counts, and which parameters are a
 * built-in default rather than a measurement of this corpus.
 *
 * Before this card a finished training job said "Done" and nothing else, and
 * every one of these facts was on the ledger row. The bars are hand-rolled
 * DOM (frontend-data-ui): one row per field, width from a custom property,
 * the number beside it.
 */
export function TrainingCard({
  training,
  org,
  ds,
}: {
  training: TrainingFacts;
  org: string;
  ds: string;
}) {
  const fields = [...training.bitsPerField].sort((a, b) => b.bits - a.bits);
  const most = Math.max(...fields.map((row) => row.bits), 0);
  const unsettled = training.notConverged;
  return (
    <Card data-testid="training-result">
      <CardHeader className="p-4 pb-1 lg:p-6 lg:pb-2">
        <CardTitle className="text-muted-foreground text-xs font-medium tracking-wide uppercase">
          What training learned
        </CardTitle>
      </CardHeader>
      <CardContent className="flex flex-col gap-5 p-4 pt-2 text-sm lg:p-6 lg:pt-3">
        <div className="flex items-start gap-2.5" data-testid="training-convergence">
          {training.converged === false ? (
            <AlertTriangle className="text-caution mt-0.5 size-4 shrink-0" aria-hidden="true" />
          ) : (
            <CheckCircle2 className="text-positive mt-0.5 size-4 shrink-0" aria-hidden="true" />
          )}
          <p>
            {training.converged === false ? (
              <>
                <span className="font-medium">Not every rule settled.</span>{" "}
                {unsettled.length > 0
                  ? `Training stopped at its iteration cap before ${unsettled.join(", ")} settled. `
                  : "Training stopped at its iteration cap. "}
                The model is still usable; those rules&apos; pairs are too few or too uneven to pin
                down.
              </>
            ) : (
              <>
                <span className="font-medium">Converged.</span>{" "}
                {training.sessions !== null &&
                  `${String(training.sessions)} training ${training.sessions === 1 ? "session" : "sessions"} settled`}
                {training.maxIterations !== null &&
                  `, the slowest within ${String(training.maxIterations)} ${training.maxIterations === 1 ? "iteration" : "iterations"}`}
                .
              </>
            )}{" "}
            {training.labelsUsed !== null &&
              training.labelsUsed > 0 &&
              `It used ${training.labelsUsed.toLocaleString("en-US")} of your labels.`}
          </p>
        </div>

        {fields.length > 0 && (
          <div>
            <h3 className="text-sm font-medium">How much each field counts</h3>
            <p className="text-muted-foreground mt-0.5 text-xs">
              The evidence a full agreement on the field adds, in bits. Each bit doubles the odds
              that two records are the same.
            </p>
            <ol className="mt-3 flex flex-col gap-1.5" data-testid="training-fields">
              {fields.map((row) => (
                <li
                  key={row.field}
                  className="grid grid-cols-[minmax(6rem,10rem)_1fr_4.5rem] items-center gap-3"
                  data-testid={`training-field-${row.field}`}
                >
                  <span className="truncate font-mono text-xs" title={row.field}>
                    {row.field}
                  </span>
                  <span className="bg-muted relative h-2 rounded-full" aria-hidden="true">
                    <span
                      className="bg-foreground/70 absolute inset-y-0 left-0 w-(--bar-w) rounded-full"
                      style={
                        {
                          "--bar-w": `${String(most > 0 ? Math.max(0, (row.bits / most) * 100) : 0)}%`,
                        } as CSSProperties
                      }
                    />
                  </span>
                  <span className="text-right font-mono text-xs tabular-nums">
                    {row.bits.toFixed(1)} bits
                  </span>
                </li>
              ))}
            </ol>
            {training.fullAgreementBits !== null && (
              <p className="text-muted-foreground mt-2 text-xs tabular-nums">
                Every field agreeing adds {training.fullAgreementBits.toFixed(1)} bits in all.
              </p>
            )}
          </div>
        )}

        {training.scaleDiverges === true && (
          <p className="flex items-start gap-2.5" data-testid="training-scale">
            <AlertTriangle className="text-caution mt-0.5 size-4 shrink-0" aria-hidden="true" />
            <span>
              <span className="font-medium">This corpus speaks on a different scale.</span> Its full
              agreement is more than twice, or under half, what a model built from settings alone
              assumes, so a threshold tuned on one of those models may not mean the same on this
              one.
            </span>
          </p>
        )}

        {training.levelsDefaulted.length > 0 && (
          <div data-testid="training-defaulted">
            <h3 className="text-sm font-medium">Measured from a default</h3>
            <p className="text-muted-foreground mt-0.5 text-xs">
              No pairs here exercised these levels, so they keep a built-in default rather than a
              figure from your records.
            </p>
            <ul className="mt-2 flex flex-col gap-0.5 font-mono text-xs">
              {training.levelsDefaulted.slice(0, LEVELS_SHOWN).map((level) => (
                <li key={level}>{level}</li>
              ))}
            </ul>
            {training.levelsDefaulted.length > LEVELS_SHOWN && (
              <details className="mt-1">
                <summary className="text-muted-foreground cursor-pointer text-xs">
                  {training.levelsDefaulted.length - LEVELS_SHOWN} more
                </summary>
                <ul className="mt-1 flex flex-col gap-0.5 font-mono text-xs">
                  {training.levelsDefaulted.slice(LEVELS_SHOWN).map((level) => (
                    <li key={level}>{level}</li>
                  ))}
                </ul>
              </details>
            )}
          </div>
        )}

        <div className="flex flex-wrap items-center gap-3">
          <p className="text-muted-foreground text-xs">
            The trained model is saved as a draft. It scores nothing until someone activates it.
          </p>
          <span className="flex-1" />
          <Button asChild size="sm" variant="outline" data-testid="training-models-link">
            <Link href={`/${org}/${ds}/settings/models`}>Compare and activate</Link>
          </Button>
        </div>
      </CardContent>
    </Card>
  );
}
