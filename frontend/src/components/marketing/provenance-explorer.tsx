"use client";
import { useState } from "react";
import { ArrowDown, ArrowRight, Check } from "lucide-react";
import { Button } from "@/components/ui/button";

import { MERIDIAN_SOURCES } from "./scene/meridian";
import { SourceMark, useGoldenRules } from "./scene/golden-rules";
import { FIELDS, explain, fieldOf, ruleOf, sourceOf } from "./scene/rules-model";

/**
 * Trace any field of Meridian's golden record back to the source values it was
 * chosen from, the rule that chose it, and why: the record the visitor just
 * built on the rule desk above (golden-rules.tsx), so the trace explains their
 * own choices and the two can never disagree.
 */
export function ProvenanceExplorer() {
  const { decisions } = useGoldenRules();
  const [selected, setSelected] = useState(0);
  const decision = decisions[selected] ?? decisions[0];
  if (!decision) return null;
  const field = fieldOf(decision.field);
  const held = decision.held.map((key) => sourceOf(key).label);
  const tie = decision.decidedBy !== decision.rule;
  return (
    <div data-testid="marketing-provenance">
      <div className="mb-6 flex flex-wrap gap-2" role="group" aria-label="Trace a field">
        {FIELDS.map((item, index) => (
          <Button
            key={item.key}
            variant={index === selected ? "secondary" : "ghost"}
            className="min-h-11"
            aria-pressed={index === selected}
            onClick={() => {
              setSelected(index);
            }}
          >
            {item.label}
          </Button>
        ))}
      </div>
      <div className="grid items-center gap-3 sm:grid-cols-[1fr_auto_1fr]">
        <ul className="divide-y border-y" aria-label="Source values">
          {MERIDIAN_SOURCES.map((source) => {
            const kept = decision.held.includes(source.key);
            const candidate = decision.ranked.find((c) => c.source === source.key);
            return (
              <li
                key={source.key}
                className={`border-l-2 px-3 py-3 ${kept ? "bg-muted border-l-foreground" : "border-l-transparent"}`}
              >
                <p className="text-muted-foreground mb-1 flex items-center justify-between text-xs">
                  <span className="flex items-center gap-1.5">
                    <SourceMark source={source.key} size={16} />
                    {source.label}
                  </span>
                  {kept && (
                    <span className="flex items-center gap-1 text-xs">
                      <Check size={12} aria-hidden="true" />
                      Selected
                    </span>
                  )}
                </p>
                <p className="text-sm break-words">{candidate?.shown || "—"}</p>
              </li>
            );
          })}
        </ul>
        <ArrowRight
          className="text-muted-foreground hidden sm:block"
          size={18}
          aria-hidden="true"
        />
        <ArrowDown
          className="text-muted-foreground mx-auto sm:hidden"
          size={18}
          aria-hidden="true"
        />
        <div
          className="border-y py-5"
          aria-live="polite"
          aria-atomic="true"
          data-testid="provenance-result"
        >
          <p className="text-muted-foreground text-xs">Golden record · {field.label}</p>
          <p className="mt-3 text-lg font-medium break-words">{decision.winner.shown}</p>
          <dl className="mt-6 space-y-3 text-xs">
            <div>
              <dt className="text-muted-foreground">{held.length > 1 ? "Sources" : "Source"}</dt>
              <dd className="mt-1">{held.join(", ")}</dd>
            </div>
            <div>
              <dt className="text-muted-foreground">Rule</dt>
              <dd className="mt-1">
                {ruleOf(decision.rule).phrase}
                {tie ? ", then the source you trust most" : ""}
              </dd>
            </div>
          </dl>
        </div>
      </div>
      <p className="text-muted-foreground mt-5 min-h-16 text-sm leading-relaxed">
        {explain(decision)}
      </p>
    </div>
  );
}
