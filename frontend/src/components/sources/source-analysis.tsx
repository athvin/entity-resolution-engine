"use client";

import Link from "next/link";
import { CircleAlert, Sparkles } from "lucide-react";

import { Button } from "@/components/ui/button";
import { BffRequestError } from "@/lib/api/client";
import {
  useSourceAnalysis,
  type AnalysisCleanup,
  type AnalysisColumn,
  type SourceAnalysis,
} from "@/lib/query/source-analysis";

/** A rule as the config writes it: `trim`, `strip "()-"`. */
export function ruleText(rule: AnalysisCleanup["rule"]): string {
  const chars = typeof rule.chars === "string" ? ` "${rule.chars}"` : "";
  return `${rule.op}${chars}`;
}

/** `92% sure`, the way the review screen says a confidence. */
export function sure(confidence: number): string {
  return `${(confidence * 100).toFixed(0)}% sure`;
}

/**
 * Where the proposal came from, in one line. The model's reading is merged in
 * only when the org's switch is on; otherwise er-server says why, and the
 * proposal is the statistics' alone — which is still a proposal worth having.
 */
export function AnalysisSource({ analysis }: { analysis: SourceAnalysis }) {
  return analysis.ai_status === "answered" ? (
    <p
      className="text-muted-foreground flex items-center gap-1.5 text-xs"
      data-testid="analysis-source"
    >
      <Sparkles className="size-3.5 shrink-0" aria-hidden />
      From the statistics and {analysis.model ?? "the model"}, which saw column names and value
      shapes — never your data.
    </p>
  ) : (
    <p className="text-muted-foreground text-xs" data-testid="analysis-source">
      {analysis.ai_detail ?? "From the source's statistics and column names alone."}
    </p>
  );
}

/**
 * Whether the source's rows fit the dataset's grain, and the cleanup proposed
 * for its mapped attributes — the two parts of a proposal that are not a field
 * the wizard fills.
 */
export function AnalysisNotes({
  analysis,
  builderHref,
}: {
  analysis: SourceAnalysis;
  /** Where the transform builder opens on an attribute of this source
   * (#1698); without one — a sample, not yet a source — cleanup is said in
   * words only. */
  builderHref?: ((attribute: string) => string) | undefined;
}) {
  return (
    <>
      {analysis.grain.map((warning) => (
        // Caution, with the glyph and the words carrying it: the colour never
        // stands alone.
        <div
          key={warning.code}
          role="note"
          className="border-caution/40 bg-caution-subtle flex gap-2 rounded-md border p-3 text-sm"
          data-testid={`analysis-grain-${warning.code}`}
        >
          <CircleAlert className="text-caution mt-0.5 size-4 shrink-0" aria-hidden />
          <div className="flex flex-col gap-1">
            <span>{warning.message}</span>
            {warning.evidence.length > 0 && (
              <span className="text-muted-foreground text-xs">
                Shown by{" "}
                {warning.evidence.map((column, index) => (
                  <span key={column}>
                    {index > 0 && ", "}
                    <code>{column}</code>
                  </span>
                ))}
              </span>
            )}
          </div>
        </div>
      ))}
      {analysis.cleanup.length > 0 && (
        <div className="flex flex-col gap-1 text-sm" data-testid="analysis-cleanup">
          <span className="font-medium">Suggested cleanup</span>
          <ul className="flex flex-col gap-1">
            {analysis.cleanup.map((item) => (
              <li
                key={`${item.attribute}-${ruleText(item.rule)}`}
                className="text-muted-foreground text-xs"
              >
                <code>{item.attribute}</code>: <code>{ruleText(item.rule)}</code> — {item.reason}
                {builderHref && (
                  <>
                    {" "}
                    <Link
                      href={builderHref(item.attribute)}
                      className="text-brand-ink font-medium underline-offset-4 hover:underline"
                      data-testid={`analysis-cleanup-try-${item.attribute}`}
                    >
                      Try it on this source&apos;s values
                    </Link>
                  </>
                )}
              </li>
            ))}
          </ul>
          <span className="text-muted-foreground text-xs">
            {builderHref
              ? "Cleanup applies to every source in the dataset, so nothing is added here: the transform builder shows a rule's effect on real values before you add it."
              : "Cleanup applies to every source in the dataset, so it is not added here. Once this source has delivered, its analysis on the Sources page opens each rule in the transform builder."}
          </span>
        </div>
      )}
    </>
  );
}

function Candidate({ label, choice }: { label: string; choice: AnalysisColumn | undefined }) {
  return (
    <div className="flex flex-col gap-0.5 text-sm">
      <span className="text-muted-foreground text-xs">{label}</span>
      {choice ? (
        <>
          <span>
            <code className="font-medium">{choice.column}</code>{" "}
            <span className="text-muted-foreground text-xs tabular-nums">
              {sure(choice.confidence)}
            </span>
          </span>
          <span className="text-muted-foreground text-xs">{choice.reason}</span>
        </>
      ) : (
        <span className="text-muted-foreground text-xs">No confident candidate.</span>
      )}
    </div>
  );
}

/** A delivered source's proposal, read-only: the config is where it changes. */
export function AnalysisProposal({
  analysis,
  builderHref,
}: {
  analysis: SourceAnalysis;
  builderHref?: ((attribute: string) => string) | undefined;
}) {
  return (
    <div className="flex flex-col gap-3" data-testid="analysis-proposal">
      <AnalysisSource analysis={analysis} />
      <div className="grid gap-3 sm:grid-cols-2">
        <Candidate label="Record key" choice={analysis.record_key[0]} />
        <Candidate label="Last changed" choice={analysis.updated_at[0]} />
      </div>
      {analysis.mappings.length > 0 && (
        <ul className="flex flex-col gap-1 text-sm" data-testid="analysis-mappings">
          {analysis.mappings.map((mapping) => (
            <li key={mapping.attribute} className="flex flex-wrap items-baseline gap-x-2">
              <code>{mapping.attribute}</code>
              <span aria-hidden>←</span>
              <span className="sr-only">from</span>
              <code className="font-medium">{mapping.column}</code>
              <span className="text-muted-foreground text-xs">{mapping.reason}</span>
            </li>
          ))}
        </ul>
      )}
      <AnalysisNotes analysis={analysis} builderHref={builderHref} />
    </div>
  );
}

/**
 * Analyse a delivered source from its latest raw profile — any adapter, since
 * every delivery is profiled. Nothing is applied: what it proposes is changed
 * in the source's config, by a person.
 */
export function SourceAnalysisPanel({
  org,
  ds,
  source,
}: {
  org: string;
  ds: string;
  source: string;
}) {
  const analyse = useSourceAnalysis(org, ds);
  return (
    <div className="flex flex-col gap-3" data-testid={`source-${source}-analysis`}>
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
        <Button
          variant="outline"
          size="sm"
          disabled={analyse.isPending}
          onClick={() => {
            analyse.mutate({ source });
          }}
          data-testid={`source-${source}-analyse`}
        >
          <Sparkles aria-hidden />
          {analyse.isPending ? "Analysing…" : "Analyse"}
        </Button>
        {analyse.isError && (
          <span className="text-xs" role="alert" data-testid={`source-${source}-analysis-error`}>
            {analyse.error instanceof BffRequestError
              ? analyse.error.message
              : "the analysis could not be run"}
          </span>
        )}
      </div>
      {analyse.data && (
        <AnalysisProposal
          analysis={analyse.data}
          builderHref={(attribute) =>
            `/${org}/${ds}/settings/config?transform_source=${encodeURIComponent(source)}&transform_attribute=${encodeURIComponent(attribute)}#transform-builder`
          }
        />
      )}
    </div>
  );
}
