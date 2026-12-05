"use client";

import { useEffect, useRef, useState } from "react";
import { ArrowDown, ArrowUp, Plus, Wand2, X } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Skeleton } from "@/components/ui/skeleton";
import { BffRequestError } from "@/lib/api/client";
import { attributeLabel } from "@/lib/domain/attributes";
import { applyEdits, type ConfigTransforms } from "@/lib/domain/config";
import {
  BUILDER_OPS,
  analysisSuggestions,
  describeRule,
  ruleFromForm,
  suggestedRules,
  type TransformRule,
} from "@/lib/domain/transform-rules";
import { isProfiled, useProfile } from "@/lib/query/profile";
import { useSourceAnalysis } from "@/lib/query/source-analysis";
import { useTransformPreview, type TransformPreview } from "@/lib/query/transform-preview";
import { cn } from "@/lib/utils";

/** Rule parameters are typed into inputs, so the draft waits for a pause. */
function useDebounced<T>(value: T, ms: number): T {
  const [settled, setSettled] = useState(value);
  useEffect(() => {
    const timer = setTimeout(() => {
      setSettled(value);
    }, ms);
    return () => {
      clearTimeout(timer);
    };
  }, [value, ms]);
  return settled;
}

function percent(share: number): string {
  return `${String(Math.round(share * 100))}%`;
}

/**
 * The column as delivered: fill, distinct values and the most frequent ones,
 * from the source's own raw profile — the evidence a rule is written against.
 */
function ColumnProfileStrip({
  org,
  ds,
  source,
  column,
}: {
  org: string;
  ds: string;
  source: string;
  column: string;
}) {
  const profile = useProfile(org, ds, "raw", source, 1);
  if (profile.isPending) return <Skeleton className="h-10 w-full" />;
  if (!isProfiled(profile.data)) {
    return (
      <p className="text-muted-foreground text-xs" data-testid="transform-profile-missing">
        This source has no profile yet — every delivery is profiled as it lands.
      </p>
    );
  }
  const shape = profile.data.columns.find((c) => c.column_name === column);
  if (shape === undefined) {
    return (
      <p className="text-muted-foreground text-xs" data-testid="transform-profile-missing">
        The latest profile of {source} has no column {column}.
      </p>
    );
  }
  const populated = shape.non_null_count - shape.blank_count;
  const fill = shape.row_count > 0 ? populated / shape.row_count : 0;
  return (
    <div className="flex flex-col gap-1.5 text-xs" data-testid="transform-profile">
      <div className="text-muted-foreground flex flex-wrap gap-x-4 gap-y-1">
        <span>
          <span className="text-foreground font-medium tabular-nums">{percent(fill)}</span> filled
        </span>
        <span>
          <span className="text-foreground font-medium tabular-nums">
            {(shape.distinct_exact ?? shape.distinct_approx).toLocaleString("en-US")}
          </span>{" "}
          distinct
        </span>
        {shape.distinct_normalized !== null && (
          <span>
            <span className="text-foreground font-medium tabular-nums">
              {shape.distinct_normalized.toLocaleString("en-US")}
            </span>{" "}
            after case and spacing
          </span>
        )}
      </div>
      {(shape.top_values ?? []).length > 0 && (
        <div className="flex flex-wrap gap-1">
          {(shape.top_values ?? []).slice(0, 6).map((top) => (
            <span
              key={top.rank}
              className="bg-secondary text-secondary-foreground rounded-full px-2 py-0.5 font-mono text-[11px]"
            >
              {top.value ?? "—"} · {percent(top.share)}
            </span>
          ))}
        </div>
      )}
    </div>
  );
}

/** Raw → each rule → standardized, one row per distinct raw value. */
function PreviewTable({ preview, pending }: { preview: TransformPreview; pending: boolean }) {
  if (preview.values.length === 0) {
    return (
      <p className="text-muted-foreground text-xs" data-testid="transform-preview-empty">
        This source has delivered no records yet, so there is nothing to try the rules on.
      </p>
    );
  }
  const stdColumns = preview.values[0]?.standardized.map((c) => c.column) ?? [];
  return (
    <div
      className={cn("flex flex-col gap-2", pending && "opacity-60")}
      aria-busy={pending}
      data-testid="transform-preview"
    >
      <p className="text-muted-foreground text-xs" data-testid="transform-preview-summary">
        The {String(preview.values.length)} most frequent of{" "}
        {preview.distinct_values.toLocaleString("en-US")} distinct values in{" "}
        <span className="font-mono">{preview.column}</span>, across{" "}
        {preview.records.toLocaleString("en-US")} records.
      </p>
      <div className="overflow-x-auto rounded-md border">
        <table className="w-full text-xs">
          <thead className="text-muted-foreground">
            <tr className="border-b">
              <th scope="col" className="px-2 py-1 text-left font-normal">
                As delivered
              </th>
              {preview.rules.map((rule, index) => (
                <th key={index} scope="col" className="px-2 py-1 text-left font-normal">
                  {describeRule(rule)}
                </th>
              ))}
              {stdColumns.map((column) => (
                <th key={column} scope="col" className="px-2 py-1 text-left font-normal">
                  {attributeLabel(column)} (standardized)
                </th>
              ))}
              <th scope="col" className="px-2 py-1 text-right font-normal">
                Records
              </th>
            </tr>
          </thead>
          <tbody>
            {preview.values.map((value, row) => {
              const changed = value.final_value !== value.raw;
              return (
                <tr
                  key={`${value.example_record_id}:${String(row)}`}
                  className="border-b last:border-b-0"
                  data-testid={`transform-row-${String(row)}`}
                  data-changed={changed ? "true" : "false"}
                >
                  <td className="px-2 py-1 font-mono break-all">{value.raw ?? "—"}</td>
                  {value.steps.map((step, index) => (
                    <td
                      key={index}
                      className={cn(
                        "px-2 py-1 font-mono break-all",
                        index === value.steps.length - 1 && changed && "font-medium",
                      )}
                    >
                      {step ?? "—"}
                    </td>
                  ))}
                  {value.standardized.map((column) => (
                    <td key={column.column} className="px-2 py-1 font-mono break-all">
                      {column.value ?? "—"}
                    </td>
                  ))}
                  <td className="text-muted-foreground px-2 py-1 text-right tabular-nums">
                    {value.records.toLocaleString("en-US")}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </div>
  );
}

/**
 * The transform builder (#1615): pick a source and an attribute, see what its
 * column holds, add cleanup rules and watch the raw values change before
 * anything is published. Edits go into the studio's draft like every other
 * card's, so Publish carries them.
 */
export function TransformBuilder({
  org,
  ds,
  activeYaml,
  sourceColumns,
  transforms,
  onChange,
  editable,
  initialSource,
  initialAttribute,
}: {
  org: string;
  ds: string;
  activeYaml: string;
  sourceColumns: Record<string, Record<string, string>>;
  transforms: ConfigTransforms;
  onChange: (next: ConfigTransforms) => void;
  editable: boolean;
  /** Open on this source and field — the sources page's "try it" link (#1698).
   * Opening this way also asks for the source's analysis once. */
  initialSource?: string | undefined;
  initialAttribute?: string | undefined;
}) {
  const sources = Object.keys(sourceColumns).sort();
  const [source, setSource] = useState(
    initialSource !== undefined && sources.includes(initialSource)
      ? initialSource
      : (sources[0] ?? ""),
  );
  const mapping = sourceColumns[source] ?? {};
  const attributes = Object.keys(mapping);
  const [attribute, setAttribute] = useState(
    initialAttribute !== undefined && attributes.includes(initialAttribute)
      ? initialAttribute
      : (attributes[0] ?? ""),
  );
  const current = attributes.includes(attribute) ? attribute : (attributes[0] ?? "");
  const column = mapping[current] ?? "";
  const rules: TransformRule[] = transforms[current] ?? [];

  const [op, setOp] = useState(BUILDER_OPS[0]?.op ?? "trim");
  const [params, setParams] = useState<Record<string, string>>({});
  const [formError, setFormError] = useState<string | null>(null);

  const draftYaml = applyEdits(activeYaml, { transforms });
  const settled = useDebounced(draftYaml, 400);
  const preview = useTransformPreview(
    org,
    ds,
    source !== "" && current !== "" ? { yaml: settled, source, attribute: current } : null,
  );
  const findings = useProfile(org, ds, "raw", source, 1);
  // #1698: the source's analysis (#1614) proposes cleanup per attribute; its
  // proposals sit beside the profile's, for the source it was asked about.
  const analysis = useSourceAnalysis(org, ds);
  const analysed = analysis.data?.source === source ? analysis.data : undefined;
  const asked = useRef(false);
  useEffect(() => {
    // Arriving from a "try it" link: bring the builder into view once.
    if (initialSource !== undefined) {
      document.getElementById("transform-builder")?.scrollIntoView({ block: "start" });
    }
  }, [initialSource]);
  useEffect(() => {
    if (asked.current || !editable || initialSource === undefined) return;
    if (source !== initialSource) return;
    asked.current = true;
    analysis.mutate({ source });
  }, [analysis, editable, initialSource, source]);
  const suggestions = [
    ...(isProfiled(findings.data)
      ? suggestedRules(findings.data.findings, column, current)
      : suggestedRules([], column, current)),
    ...analysisSuggestions(analysed?.cleanup ?? [], current),
  ];

  function setRules(next: TransformRule[]) {
    // Rebuilt rather than deleted from, so an attribute left with no rules
    // drops out of the block instead of lingering as an empty list.
    const others = Object.entries(transforms).filter(([name]) => name !== current);
    onChange(Object.fromEntries(next.length === 0 ? others : [...others, [current, next]]));
  }

  function move(index: number, delta: -1 | 1) {
    const next = [...rules];
    const target = index + delta;
    if (target < 0 || target >= next.length) return;
    const [rule] = next.splice(index, 1);
    if (rule === undefined) return;
    next.splice(target, 0, rule);
    setRules(next);
  }

  const spec = BUILDER_OPS.find((candidate) => candidate.op === op);
  const failure =
    preview.error instanceof BffRequestError
      ? preview.error.message
      : preview.error
        ? "the preview could not be computed"
        : null;

  if (sources.length === 0) return null;
  return (
    <Card id="transform-builder" data-testid="transform-builder">
      <CardHeader className="p-4 pb-1 lg:p-6 lg:pb-2">
        <CardTitle className="text-muted-foreground text-xs font-medium tracking-wide uppercase">
          Cleanup rules — try them on your raw data
        </CardTitle>
      </CardHeader>
      <CardContent className="flex flex-col gap-4 p-4 pt-2 lg:p-6 lg:pt-2">
        <div className="flex flex-wrap items-end gap-3">
          <label className="flex flex-col gap-1 text-xs">
            <span className="text-muted-foreground">Source</span>
            <select
              className="border-input bg-background h-11 rounded-md border px-2 text-sm sm:h-9"
              value={source}
              onChange={(event) => {
                setSource(event.target.value);
              }}
              data-testid="transform-source"
            >
              {sources.map((name) => (
                <option key={name} value={name}>
                  {name}
                </option>
              ))}
            </select>
          </label>
          <label className="flex flex-col gap-1 text-xs">
            <span className="text-muted-foreground">Field</span>
            <select
              className="border-input bg-background h-11 rounded-md border px-2 text-sm sm:h-9"
              value={current}
              onChange={(event) => {
                setAttribute(event.target.value);
              }}
              data-testid="transform-attribute"
            >
              {attributes.map((name) => (
                <option key={name} value={name}>
                  {attributeLabel(name)}
                </option>
              ))}
            </select>
          </label>
          {column !== "" && (
            <span className="text-muted-foreground pb-2 text-xs">
              mapped from <span className="font-mono">{column}</span>
            </span>
          )}
        </div>

        {source !== "" && column !== "" && (
          <ColumnProfileStrip org={org} ds={ds} source={source} column={column} />
        )}

        {editable && source !== "" && (
          <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-xs">
            <Button
              type="button"
              variant="outline"
              size="sm"
              className="min-h-11 sm:min-h-8"
              disabled={analysis.isPending}
              onClick={() => {
                analysis.mutate({ source });
              }}
              data-testid="transform-analyse"
            >
              <Wand2 className="size-3.5" />
              {analysis.isPending ? "Reading the source…" : "Suggest cleanup from the data"}
            </Button>
            {analysis.isError ? (
              <span role="alert" data-testid="transform-analyse-error">
                {analysis.error instanceof BffRequestError
                  ? analysis.error.message
                  : "the source could not be analysed"}
              </span>
            ) : analysed && analysisSuggestions(analysed.cleanup, current).length === 0 ? (
              <span className="text-muted-foreground" data-testid="transform-analyse-none">
                No cleanup proposed for {attributeLabel(current)}.
              </span>
            ) : null}
          </div>
        )}

        {editable && suggestions.length > 0 && (
          <div className="flex flex-col gap-1.5" data-testid="transform-suggestions">
            {suggestions.map((suggestion) => (
              <div key={suggestion.id} className="flex flex-wrap items-center gap-2 text-xs">
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  className="min-h-11 sm:min-h-8"
                  onClick={() => {
                    setRules([...rules, ...suggestion.rules]);
                  }}
                  data-testid={`transform-suggestion-${suggestion.id}`}
                >
                  <Wand2 className="size-3.5" />
                  {suggestion.label}
                </Button>
                <span className="text-muted-foreground min-w-0 flex-1">{suggestion.reason}</span>
              </div>
            ))}
          </div>
        )}

        <div className="flex flex-col gap-1.5">
          <span className="text-muted-foreground text-[11px] tracking-wide uppercase">
            Rules for {attributeLabel(current)}, applied in order before standardization
          </span>
          {rules.length === 0 ? (
            <p className="text-muted-foreground text-xs" data-testid="transform-rules-empty">
              No rules: the value is standardized as delivered.
            </p>
          ) : (
            <ol className="flex flex-col gap-1" data-testid="transform-rules">
              {rules.map((rule, index) => (
                <li
                  key={`${String(index)}:${JSON.stringify(rule)}`}
                  className="flex items-center gap-2 rounded-md border px-2 py-1 text-sm"
                  data-testid={`transform-rule-${String(index)}`}
                >
                  <span className="text-muted-foreground w-5 font-mono text-xs tabular-nums">
                    {index + 1}
                  </span>
                  <span className="min-w-0 flex-1 truncate font-mono text-xs">
                    {describeRule(rule)}
                  </span>
                  {editable && (
                    <>
                      <button
                        type="button"
                        className="hover:bg-accent inline-flex size-11 items-center justify-center rounded-md disabled:opacity-40 sm:size-8"
                        aria-label="Apply this rule earlier"
                        disabled={index === 0}
                        onClick={() => {
                          move(index, -1);
                        }}
                      >
                        <ArrowUp className="size-4" />
                      </button>
                      <button
                        type="button"
                        className="hover:bg-accent inline-flex size-11 items-center justify-center rounded-md disabled:opacity-40 sm:size-8"
                        aria-label="Apply this rule later"
                        disabled={index === rules.length - 1}
                        onClick={() => {
                          move(index, 1);
                        }}
                      >
                        <ArrowDown className="size-4" />
                      </button>
                      <button
                        type="button"
                        className="hover:bg-accent inline-flex size-11 items-center justify-center rounded-md sm:size-8"
                        aria-label={`Remove ${describeRule(rule)}`}
                        onClick={() => {
                          setRules(rules.filter((_, i) => i !== index));
                        }}
                        data-testid={`transform-remove-${String(index)}`}
                      >
                        <X className="size-4" />
                      </button>
                    </>
                  )}
                </li>
              ))}
            </ol>
          )}
        </div>

        {editable && (
          <form
            className="flex flex-wrap items-end gap-2"
            onSubmit={(event) => {
              event.preventDefault();
              const built = ruleFromForm(op, params);
              if ("error" in built) {
                setFormError(built.error);
                return;
              }
              setFormError(null);
              setParams({});
              setRules([...rules, built.rule]);
            }}
            data-testid="transform-add"
          >
            <label className="flex flex-col gap-1 text-xs">
              <span className="text-muted-foreground">Add a rule</span>
              <select
                className="border-input bg-background h-11 rounded-md border px-2 text-sm sm:h-9"
                value={op}
                onChange={(event) => {
                  setOp(event.target.value);
                  setParams({});
                  setFormError(null);
                }}
                data-testid="transform-op"
              >
                {BUILDER_OPS.map((candidate) => (
                  <option key={candidate.op} value={candidate.op}>
                    {candidate.label}
                  </option>
                ))}
              </select>
            </label>
            {spec?.params.map((param) => (
              <label key={param.key} className="flex flex-col gap-1 text-xs">
                <span className="text-muted-foreground">{param.label}</span>
                <Input
                  className="h-11 w-36 sm:h-9"
                  inputMode={param.kind === "number" ? "numeric" : undefined}
                  value={params[param.key] ?? ""}
                  onChange={(event) => {
                    setParams((currentParams) => ({
                      ...currentParams,
                      [param.key]: event.target.value,
                    }));
                  }}
                  data-testid={`transform-param-${param.key}`}
                />
              </label>
            ))}
            <Button
              type="submit"
              size="sm"
              className="min-h-11 sm:min-h-9"
              data-testid="transform-add-rule"
            >
              <Plus className="size-3.5" />
              Add
            </Button>
            {formError !== null && (
              <p className="text-negative w-full text-xs" role="alert">
                {formError}
              </p>
            )}
          </form>
        )}

        {failure !== null ? (
          <p className="text-negative text-xs" role="alert" data-testid="transform-preview-error">
            {failure}
          </p>
        ) : preview.data ? (
          <PreviewTable preview={preview.data} pending={preview.isFetching} />
        ) : (
          preview.isFetching && <Skeleton className="h-32 w-full" />
        )}
      </CardContent>
    </Card>
  );
}
