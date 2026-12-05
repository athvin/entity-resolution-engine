"use client";

import { ArrowDown, ArrowUp, GripVertical } from "lucide-react";
import {
  createContext,
  useContext,
  useMemo,
  useRef,
  useState,
  type PointerEvent,
  type ReactNode,
} from "react";

import { Button } from "@/components/ui/button";
import { RecordGlyph, RecordMark } from "../demo/record-marks";
import { GoldenCard } from "./marks";
import type { MeridianSourceKey } from "./meridian";
import {
  CONFIG_CALLS,
  DEFAULT_RULES,
  DEFAULT_TRUST,
  GOLDEN,
  RULES,
  configLines,
  decideAll,
  describeChange,
  fieldOf,
  moveSource,
  placeSource,
  provenance,
  ruleOf,
  sourceOf,
  type Decision,
  type FieldKey,
  type RuleKey,
  type Rules,
  type Trust,
} from "./rules-model";
import "./golden-rules.css";

type GoldenRules = {
  rules: Rules;
  trust: Trust;
  decisions: readonly Decision[];
  /** The last change, in words: the desk's status line. */
  said: string;
  setRule: (field: FieldKey, rule: RuleKey) => void;
  setTrust: (trust: Trust) => void;
  reset: () => void;
};

const Context = createContext<GoldenRules | null>(null);

/**
 * The visitor's rules for Meridian's golden record, shared by the desk that
 * sets them and the trace that explains them, so the trace always describes
 * the record on screen. Children are server-rendered sections; only the two
 * islands inside read this.
 */
export function GoldenRulesProvider({ children }: { children: ReactNode }) {
  const [rules, setRules] = useState<Rules>(DEFAULT_RULES);
  const [trust, setTrustState] = useState<Trust>(DEFAULT_TRUST);
  const [said, setSaid] = useState(
    "Pick a rule for each field, or move a source up or down the trust order.",
  );
  const value = useMemo<GoldenRules>(() => {
    const decisions = decideAll(rules, trust);
    const change = (nextRules: Rules, nextTrust: Trust, what: string) => {
      setSaid(describeChange(what, decisions, decideAll(nextRules, nextTrust)));
    };
    return {
      rules,
      trust,
      decisions,
      said,
      setRule: (field, rule) => {
        if (rules[field] === rule) return;
        const next = { ...rules, [field]: rule };
        change(next, trust, `${fieldOf(field).label}: ${ruleOf(rule).phrase}.`);
        setRules(next);
      },
      setTrust: (next) => {
        if (next.join() === trust.join()) return;
        change(rules, next, `Trust order: ${next.map((key) => sourceOf(key).label).join(", ")}.`);
        setTrustState(next);
      },
      reset: () => {
        change(DEFAULT_RULES, DEFAULT_TRUST, "Back to the page's rules.");
        setRules(DEFAULT_RULES);
        setTrustState(DEFAULT_TRUST);
      },
    };
  }, [rules, trust, said]);
  return <Context.Provider value={value}>{children}</Context.Provider>;
}

export function useGoldenRules(): GoldenRules {
  const value = useContext(Context);
  if (!value) throw new Error("useGoldenRules needs a GoldenRulesProvider");
  return value;
}

/**
 * A source's record mark (demo/record-marks.tsx, the home page's grammar): a
 * cleaned record's circle with its source inside, Salesforce's glyph, the
 * API's badge, and CSV spelled out, all in ink.
 */
export function SourceMark({ source, size = 22 }: { source: MeridianSourceKey; size?: number }) {
  if (source === "salesforce")
    return <RecordMark kind="standardized" source="Salesforce" size={size} />;
  if (source === "api") return <RecordMark kind="standardized" source="Custom API" size={size} />;
  return (
    <svg
      className="dz-record-mark"
      viewBox="-13 -13 26 26"
      width={size}
      height={size}
      aria-hidden="true"
      data-mark="standardized"
      data-mark-source="CSV upload"
    >
      <RecordGlyph kind="standardized" />
      <text
        textAnchor="middle"
        dominantBaseline="central"
        fontSize={6.4}
        fontWeight={600}
        fill="currentColor"
      >
        CSV
      </text>
    </svg>
  );
}

/** The trust order: drag a source (mouse or pen), or move it with its buttons. */
function TrustOrder() {
  const { trust, setTrust } = useGoldenRules();
  const list = useRef<HTMLOListElement>(null);
  const [dragging, setDragging] = useState<MeridianSourceKey | null>(null);

  const onPointerDown = (event: PointerEvent<HTMLLIElement>, key: MeridianSourceKey) => {
    if (event.pointerType === "touch" || event.button !== 0) return;
    if ((event.target as Element).closest("button")) return;
    try {
      event.currentTarget.setPointerCapture(event.pointerId);
    } catch {
      // A pointer already gone cannot be captured; the buttons still work.
    }
    setDragging(key);
  };
  const onPointerMove = (event: PointerEvent<HTMLLIElement>) => {
    if (!dragging || !list.current) return;
    // The source under the pointer gives its place to the one being dragged,
    // so the order, and the record, change as the pointer moves.
    const items = [...list.current.querySelectorAll<HTMLElement>("[data-source]")];
    const before = items.findIndex((item) => {
      const box = item.getBoundingClientRect();
      return event.clientY < box.top + box.height / 2;
    });
    const at = before < 0 ? items.length : before;
    const from = trust.indexOf(dragging);
    setTrust(placeSource(trust, dragging, at > from ? at - 1 : at));
  };
  const end = () => {
    setDragging(null);
  };

  return (
    <section className="rules-trust" aria-labelledby="rules-trust-title">
      <h3 id="rules-trust-title" className="rules-title">
        Trust order
        <span>First is trusted most. Drag, or use the arrows.</span>
      </h3>
      <ol ref={list} className="rules-sources" data-dragging={dragging ?? undefined}>
        {trust.map((key, index) => {
          const label = sourceOf(key).label;
          return (
            <li
              key={key}
              className="rules-source"
              data-source={key}
              data-held={dragging === key}
              onPointerDown={(event) => {
                onPointerDown(event, key);
              }}
              onPointerMove={onPointerMove}
              onPointerUp={end}
              onPointerCancel={end}
            >
              <GripVertical className="rules-grip" aria-hidden="true" />
              <span className="rules-rank" aria-hidden="true">
                {index + 1}
              </span>
              <SourceMark source={key} />
              <span className="rules-source-name">{label}</span>
              <button
                type="button"
                className="rules-move"
                aria-label={`Trust ${label} more`}
                disabled={index === 0}
                onClick={() => {
                  setTrust(moveSource(trust, key, -1));
                }}
              >
                <ArrowUp aria-hidden="true" />
              </button>
              <button
                type="button"
                className="rules-move"
                aria-label={`Trust ${label} less`}
                disabled={index === trust.length - 1}
                onClick={() => {
                  setTrust(moveSource(trust, key, 1));
                }}
              >
                <ArrowDown aria-hidden="true" />
              </button>
            </li>
          );
        })}
      </ol>
    </section>
  );
}

/** One field: its rule, and each source's value with the losers struck through. */
function FieldRule({ decision }: { decision: Decision }) {
  const { setRule } = useGoldenRules();
  const field = fieldOf(decision.field);
  const byKey = new Map(decision.ranked.map((candidate) => [candidate.source, candidate]));
  return (
    <fieldset className="rules-field" data-field={field.key}>
      <legend>{field.label}</legend>
      <div className="rules-options">
        {RULES.map((rule) => {
          const id = `rules-${field.key}-${rule.key}`;
          return (
            <span key={rule.key} className="rules-option">
              <input
                type="radio"
                id={id}
                name={`rules-${field.key}`}
                value={rule.key}
                checked={decision.rule === rule.key}
                onChange={() => {
                  setRule(field.key, rule.key);
                }}
              />
              <label htmlFor={id}>{rule.label}</label>
            </span>
          );
        })}
      </div>
      <ul className="rules-candidates" aria-label={`${field.label} in each source`}>
        {(["salesforce", "csv", "api"] as const).map((key) => {
          const candidate = byKey.get(key);
          if (!candidate) return null;
          const won = decision.held.includes(key);
          const winner = decision.winner.source === key;
          return (
            <li key={key} data-won={won} data-winner={winner}>
              <SourceMark source={key} size={18} />
              <span className="rules-value">{candidate.shown || "—"}</span>
              <span className="rules-verdict">{winner ? "wins" : won ? "agrees" : "loses"}</span>
            </li>
          );
        })}
      </ul>
    </fieldset>
  );
}

/** The configuration the choices produce, as the API takes it. */
function ApiCall() {
  const { rules, trust } = useGoldenRules();
  const lines = configLines(rules, trust);
  const path = (operation: string) => operation.replace("{ds}", "accounts");
  return (
    <figure className="rules-api" data-testid="rules-api">
      <figcaption>
        As an API call <span>the same choices, sent as configuration</span>
      </figcaption>
      {/* Scrolls sideways on a phone, so it takes focus and a name
          (axe: scrollable-region-focusable). */}
      <div
        className="rules-api-scroll"
        role="region"
        aria-label="The API call these choices make"
        tabIndex={0}
      >
        <pre>
          <code>
            <span className="rules-api-line" data-kind="request">
              {CONFIG_CALLS.draft.method} {path(CONFIG_CALLS.draft.operation)}
            </span>
            <span className="rules-api-line">{'{ "yaml": "'}</span>
            {lines.map((line, index) => (
              <span
                key={`${String(index)}:${line.text}`}
                className="rules-api-line"
                data-changed={line.changed}
                data-elided={line.elided}
              >
                {line.text}
              </span>
            ))}
            <span className="rules-api-line">{'" }'}</span>
            <span className="rules-api-line" data-kind="request">
              {CONFIG_CALLS.publish.method} {path(CONFIG_CALLS.publish.operation)}
            </span>
          </code>
        </pre>
      </div>
    </figure>
  );
}

/**
 * The rule desk: the visitor picks a rule per field and drags the sources into
 * the order they trust them, and Meridian's golden record recomposes value by
 * value, each value carrying its winning source's mark. Beside it, the
 * configuration those choices are, as the API takes it.
 *
 * Everything shown is computed by rules-model.ts from meridian.ts; nothing is
 * written per state. Every control is native (radios, buttons), so the desk
 * works from the keyboard; drag is for a mouse or pen, and the arrows do the
 * same job everywhere.
 */
export function RuleDesk() {
  const { decisions, said, reset } = useGoldenRules();
  return (
    <div className="rules-desk" data-testid="rules-desk">
      <div className="rules-main">
        <TrustOrder />
        <div className="rules-fields">
          {decisions.map((decision) => (
            <FieldRule key={decision.field} decision={decision} />
          ))}
        </div>
      </div>
      <div className="rules-side">
        <GoldenCard
          className="rules-golden"
          entity={GOLDEN.entity}
          title={GOLDEN.name}
          fields={decisions.map((decision) => ({
            field: fieldOf(decision.field).label,
            value: (
              <span
                className="rules-golden-value"
                key={`${decision.winner.source}:${decision.winner.shown}`}
              >
                {decision.winner.shown}
              </span>
            ),
            provenance: (
              <span className="rules-golden-from">
                <SourceMark source={decision.winner.source} size={13} />
                {provenance(decision)}
              </span>
            ),
          }))}
        />
        <p className="rules-status" role="status" data-testid="rules-status">
          {said}
        </p>
        <Button variant="ghost" onClick={reset} className="rules-reset">
          Back to the page&apos;s rules
        </Button>
        <ApiCall />
      </div>
    </div>
  );
}
