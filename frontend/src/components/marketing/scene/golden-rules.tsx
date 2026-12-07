"use client";

import { ArrowDown, ArrowUp, Check, GripVertical, Sparkles } from "lucide-react";
import {
  createContext,
  useContext,
  useEffect,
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
  SOURCE_TOKEN,
  SUGGEST_CALL,
  chainWords,
  configLines,
  decideAll,
  describeChange,
  fieldOf,
  moveSource,
  placeSource,
  provenance,
  ruleOf,
  sameChain,
  sourceOf,
  suggest,
  type Decision,
  type FieldKey,
  type RuleKey,
  type Rules,
  type Suggestion,
  type Trust,
} from "./rules-model";
import "./golden-rules.css";

type GoldenRules = {
  rules: Rules;
  trust: Trust;
  decisions: readonly Decision[];
  /** The last change, in words: the desk's status line. */
  said: string;
  /** The suggestion last asked for, over the draft as it was then. */
  suggestion: Suggestion | null;
  asking: boolean;
  setRule: (field: FieldKey, rule: RuleKey) => void;
  setTrust: (trust: Trust) => void;
  ask: () => void;
  acceptRule: (field: FieldKey) => void;
  acceptTrust: () => void;
  reset: () => void;
};

/** How long the suggestion takes to arrive, so the asking reads as asking. */
const ANSWER_MS = 700;

function reducedMotion(): boolean {
  return (
    typeof window !== "undefined" &&
    typeof window.matchMedia === "function" &&
    window.matchMedia("(prefers-reduced-motion: reduce)").matches
  );
}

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
    "Pick a rule for each field, or move a source up or down the trust order. Or ask AI.",
  );
  const [suggestion, setSuggestion] = useState<Suggestion | null>(null);
  const [asking, setAsking] = useState(false);
  const timer = useRef<number | null>(null);
  useEffect(
    () => () => {
      if (timer.current !== null) window.clearTimeout(timer.current);
    },
    [],
  );
  const value = useMemo<GoldenRules>(() => {
    const decisions = decideAll(rules, trust);
    const change = (nextRules: Rules, nextTrust: Trust, what: string) => {
      setSaid(describeChange(what, decisions, decideAll(nextRules, nextTrust)));
    };
    const trustWords = (order: Trust) => order.map((key) => sourceOf(key).label).join(", ");
    return {
      rules,
      trust,
      decisions,
      said,
      suggestion,
      asking,
      setRule: (field, rule) => {
        if (sameChain(rules[field], rule)) return;
        const next = { ...rules, [field]: rule };
        change(next, trust, `${fieldOf(field).label}: ${ruleOf(rule).phrase}.`);
        setRules(next);
      },
      setTrust: (next) => {
        if (next.join() === trust.join()) return;
        change(rules, next, `Trust order: ${trustWords(next)}.`);
        setTrustState(next);
      },
      ask: () => {
        if (asking) return;
        // The suggestion is over the draft as it is now, as the studio sends it.
        const answer = suggest(rules, trust);
        setAsking(true);
        setSaid("Reading how full, valid and consistent each source is, never the values.");
        const land = () => {
          timer.current = null;
          setAsking(false);
          setSuggestion(answer);
          const parts = answer.rules.length + (answer.trust ? 1 : 0);
          setSaid(
            parts === 0
              ? "Nothing to change: where your sources disagree, the rules you have already pick the value the others agree on."
              : `Suggested from the statistics: ${[
                  ...answer.rules.map((r) => `a rule for ${fieldOf(r.field).label}`),
                  ...(answer.trust ? ["a trust order"] : []),
                ].join(" and ")}, each with its reason. Accept any part; nothing is published.`,
          );
        };
        if (reducedMotion()) land();
        else timer.current = window.setTimeout(land, ANSWER_MS);
      },
      acceptRule: (field) => {
        const part = suggestion?.rules.find((r) => r.field === field);
        if (!part || sameChain(rules[field], part.suggested)) return;
        const next = { ...rules, [field]: part.suggested };
        change(next, trust, `Accepted for ${fieldOf(field).label}: ${chainWords(part.suggested)}.`);
        setRules(next);
      },
      acceptTrust: () => {
        const order = suggestion?.trust?.order.map((place) => place.source);
        if (!order || order.join() === trust.join()) return;
        change(rules, order, `Accepted the trust order: ${trustWords(order)}.`);
        setTrustState(order);
      },
      reset: () => {
        change(DEFAULT_RULES, DEFAULT_TRUST, "Back to the page's rules.");
        setRules(DEFAULT_RULES);
        setTrustState(DEFAULT_TRUST);
        setSuggestion(null);
      },
    };
  }, [rules, trust, said, suggestion, asking]);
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

/** A chain in the config's own tokens, as the suggestion and the API write it. */
function Tokens({ chain }: { chain: readonly RuleKey[] }) {
  return <code className="rules-suggest-chain">{chain.join(" › ")}</code>;
}

/** One part of the suggestion: a field's chain or the trust order, and its Accept. */
function Part({
  title,
  accepted,
  onAccept,
  acceptLabel,
  testId,
  children,
  reason,
}: {
  title: string;
  accepted: boolean | null;
  onAccept?: () => void;
  acceptLabel?: string;
  testId: string;
  children: ReactNode;
  reason: string;
}) {
  return (
    <li className="rules-suggest-part" data-testid={testId} data-accepted={accepted ?? undefined}>
      <div className="rules-suggest-row">
        <strong>{title}</strong>
        {accepted === null ? null : accepted ? (
          <span className="rules-suggest-done">
            <Check aria-hidden="true" /> In your draft
          </span>
        ) : (
          <Button variant="outline" onClick={onAccept} aria-label={acceptLabel}>
            Accept
          </Button>
        )}
      </div>
      <div className="rules-suggest-what">{children}</div>
      <p className="rules-suggest-reason">{reason}</p>
    </li>
  );
}

/**
 * "Suggest with AI": a diff beside the rules, accepted part by part (#1617).
 * A field it would change shows its chain now and the chain suggested, with
 * the reason in numbers; the trust order is a part of its own. Accepting one
 * puts it in the draft, and the golden record recomposes, as the studio's
 * preview follows each acceptance. The panel draws the same two parts in
 * every state (what each will hold, before it is asked), so asking moves
 * nothing below it.
 */
function SuggestionPanel() {
  const { rules, trust, suggestion, asking, ask, acceptRule, acceptTrust } = useGoldenRules();
  const rule = suggestion?.rules[0] ?? null;
  const order = suggestion?.trust ?? null;
  const trustAccepted =
    order !== null && order.order.every((place) => trust[place.rank - 1] === place.source);
  return (
    <section
      className="rules-suggest"
      aria-labelledby="rules-suggest-title"
      data-testid="rules-suggest"
      data-state={suggestion ? "answered" : "idle"}
    >
      <div className="rules-suggest-head">
        <h3 id="rules-suggest-title" className="rules-title">
          Suggested rules
          <span>
            From how full, valid and consistent each source&apos;s values are, never the values.
          </span>
        </h3>
        <Button onClick={ask} disabled={asking} data-testid="rules-suggest-ask">
          <Sparkles aria-hidden="true" />
          {asking ? "Reading your sources…" : "Suggest with AI"}
        </Button>
      </div>
      <ul className="rules-suggest-parts">
        {!suggestion ? (
          <>
            <Part
              title="A rule per field"
              accepted={null}
              testId="rules-suggest-field-idle"
              reason="Suggested only where the numbers support a change, with the reason in numbers."
            >
              <span className="rules-suggest-idle">The chain now, beside the chain suggested.</span>
            </Part>
            <Part
              title="A trust order"
              accepted={null}
              testId="rules-suggest-trust-idle"
              reason="Suggested only when the order should change, with its reason."
            >
              <span className="rules-suggest-idle">Your sources, most trusted first.</span>
            </Part>
          </>
        ) : (
          <>
            {rule ? (
              <Part
                title={fieldOf(rule.field).label}
                accepted={sameChain(rules[rule.field], rule.suggested)}
                onAccept={() => {
                  acceptRule(rule.field);
                }}
                acceptLabel={`Accept the suggestion for ${fieldOf(rule.field).label}`}
                testId={`rules-suggest-${rule.field}`}
                reason={rule.reason}
              >
                <span className="rules-suggest-diff">
                  <span>
                    Now <Tokens chain={rule.current} />
                  </span>
                  <span>
                    Suggested <Tokens chain={rule.suggested} />
                  </span>
                </span>
              </Part>
            ) : (
              <Part
                title="No field to change"
                accepted={null}
                testId="rules-suggest-field-none"
                reason="Where your sources disagree, the rules you have already pick the value the others agree on."
              >
                <span className="rules-suggest-idle">Every chain stays as it is.</span>
              </Part>
            )}
            {order ? (
              <Part
                title="Trust order"
                accepted={trustAccepted}
                onAccept={acceptTrust}
                acceptLabel="Accept the suggested trust order"
                testId="rules-suggest-trust"
                reason={order.reason}
              >
                <ol className="rules-suggest-order">
                  {order.order.map((place) => (
                    <li key={place.source}>
                      {place.rank}. <code>{SOURCE_TOKEN[place.source]}</code>
                      {place.now !== place.rank && (
                        <span className="rules-suggest-now"> (now {place.now})</span>
                      )}
                    </li>
                  ))}
                </ol>
              </Part>
            ) : (
              <Part
                title="Trust order: keep it"
                accepted={null}
                testId="rules-suggest-trust-none"
                reason="The statistics give no reason to reorder your sources."
              >
                <span className="rules-suggest-idle">Your sources stay in the order you set.</span>
              </Part>
            )}
          </>
        )}
      </ul>
      <p className="rules-suggest-source">
        Here, the suggestion the statistics alone make. With AI on for your organisation, on its own
        AI key or on ours once we switch it on, the model&apos;s reading is added: it sees the
        statistics, never a value. A suggestion only: nothing is published until you publish.
      </p>
    </section>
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
        As API calls{" "}
        <span>the suggestion, asked of the draft, and the same choices sent as configuration</span>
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
            <span className="rules-api-line" data-kind="request" data-testid="rules-api-suggest">
              {SUGGEST_CALL.method} {path(SUGGEST_CALL.operation)}
            </span>
            <span className="rules-api-line" data-elided="true">
              {'{ "yaml": "…the draft below…" }'}
            </span>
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
      <SuggestionPanel />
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
